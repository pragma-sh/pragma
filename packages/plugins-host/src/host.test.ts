import { mkdtemp, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { describe, expect, it } from "vitest";

import type { PluginDefinition } from "@pragma-sh/plugin";

import { PluginsHost, readSnapshot, type HostDeps } from "./host";
import type { ResolvedManifest } from "./manifest";

type Event = Record<string, unknown>;

function manifest(pluginId: string): ResolvedManifest {
  return {
    pluginId,
    dir: `/plugins/${pluginId}`,
    mainPath: `/plugins/${pluginId}/main.mjs`,
    config: {},
    scope: "global",
    root: "/home/user",
  };
}

function agentPlugin(id: string, models: unknown): PluginDefinition {
  return {
    name: id,
    __apiVersion: "1.0.0",
    agents: [{ id, name: id, launch: { command: [id] }, models, args: { model: () => [] } }],
  } as unknown as PluginDefinition;
}

/** A host over in-memory plugins, collecting every emitted event. */
function harness(
  definitions: Record<string, () => Promise<PluginDefinition | undefined>>,
  budgets: HostDeps["budgets"] = { importMs: 50, modelsMs: 20, optionsMs: 20 },
): { host: PluginsHost; events: Event[] } {
  const events: Event[] = [];
  const host = new PluginsHost({
    emit: (event) => events.push(event),
    home: "/home/user",
    budgets,
    resolveManifests: () => Promise.resolve(Object.keys(definitions).map(manifest)),
    importPlugin: (resolved) => definitions[resolved.pluginId]!(),
    runLifecycles: () => Promise.resolve(),
  });
  return { host, events };
}

function load(loadId: number, extra: Record<string, unknown> = {}): string {
  return JSON.stringify({
    type: "load",
    loadId,
    roots: [],
    gatewayUrl: "",
    gatewayToken: "",
    stateDir: "/tmp/state",
    serverBootId: "boot",
    ...extra,
  });
}

function catalogs(events: Event[]): Event[] {
  return events.filter((event) => event.type === "catalog");
}

function agentIds(event: Event | undefined): string[] {
  const catalog = event?.catalog as { agents: { id: string }[] } | undefined;
  return catalog?.agents.map((agent) => agent.id) ?? [];
}

async function until(check: () => boolean, deadline = Date.now() + 2_000): Promise<void> {
  if (check()) return;
  if (Date.now() > deadline) throw new Error("condition not met in time");
  await new Promise((resolve) => setTimeout(resolve, 5));
  await until(check, deadline);
}

describe("PluginsHost", () => {
  it("publishes a catalog without a plugin whose import hangs", async () => {
    const { host, events } = harness({
      "p.good": () => Promise.resolve(agentPlugin("good", [{ id: "m", name: "M" }])),
      "p.hung": () => new Promise(() => {}),
    });
    host.handleLine(load(1));
    await host.idle();

    const [published] = catalogs(events);
    expect(published?.loadId).toBe(1);
    expect(agentIds(published)).toEqual(["p.good.good"]);
    expect(published?.failures).toBe(1);
    expect(events.some((event) => String(event.message).includes("did not finish"))).toBe(true);
  });

  it("publishes a catalog without a plugin whose import throws", async () => {
    const { host, events } = harness({
      "p.good": () => Promise.resolve(agentPlugin("good", [{ id: "m", name: "M" }])),
      "p.broken": () => Promise.reject(new Error("globalThis.__PRAGMA__ is not installed")),
    });
    host.handleLine(load(1));
    await host.idle();

    expect(agentIds(catalogs(events)[0])).toEqual(["p.good.good"]);
  });

  it("does not let a hanging model provider block the catalog", async () => {
    const { host, events } = harness({
      "p.fast": () => Promise.resolve(agentPlugin("fast", [{ id: "m", name: "M" }])),
      "p.slow": () => Promise.resolve(agentPlugin("slow", () => new Promise(() => {}))),
    });
    host.handleLine(load(1));
    await host.idle();

    const [published] = catalogs(events);
    expect(agentIds(published)).toEqual(["p.fast.fast"]);
    expect(published?.failures).toBe(1);
  });

  it("follows a slow provider up with a second publish under the same load id", async () => {
    let release: ((models: unknown) => void) | undefined;
    const late = new Promise((resolve) => {
      release = resolve;
    });
    const { host, events } = harness({
      "p.late": () => Promise.resolve(agentPlugin("late", () => late)),
    });
    host.handleLine(load(7));
    await host.idle();
    expect(agentIds(catalogs(events)[0])).toEqual([]);

    release?.([{ id: "m", name: "M" }]);
    await until(() => catalogs(events).length === 2);
    await host.idle();
    const followUp = catalogs(events)[1];
    expect(followUp?.loadId).toBe(7);
    expect(agentIds(followUp)).toEqual(["p.late.late"]);
  });

  it("skips a queued load once a newer one arrives", async () => {
    let releaseFirst: (() => void) | undefined;
    let calls = 0;
    const { host, events } = harness(
      {
        "p.one": () => {
          calls += 1;
          if (calls === 1) {
            return new Promise((resolve) => {
              releaseFirst = () => resolve(agentPlugin("one", [{ id: "m", name: "M" }]));
            });
          }
          return Promise.resolve(agentPlugin("one", [{ id: "m", name: "M" }]));
        },
      },
      { importMs: 5_000 },
    );
    host.handleLine(load(1));
    await until(() => releaseFirst !== undefined);
    host.handleLine(load(2));
    host.handleLine(load(3));
    releaseFirst?.();
    await host.idle();

    // Load 1 was already running when 2 and 3 arrived: it is superseded, so it
    // does not publish, load 2 never runs, and load 3 publishes once.
    expect(catalogs(events).map((event) => event.loadId)).toEqual([3]);
    expect(calls).toBe(2);
  });

  it("answers a correlated request once plugins import, without waiting for providers", async () => {
    const { host, events } = harness({
      "p.slow": () => Promise.resolve(agentPlugin("slow", () => new Promise(() => {}))),
    });
    host.handleLine(JSON.stringify({ type: "accounts", requestId: "r1", op: "providers" }));
    host.handleLine(load(1));
    await until(() => events.some((event) => event.requestId === "r1"));

    const answer = events.find((event) => event.requestId === "r1");
    expect(answer?.type).toBe("accountsResult");
    expect(answer?.error).toBeUndefined();
    expect(answer?.value).toEqual([]);
  });

  it("answers a request sent mid-reload with the latest load's plugins", async () => {
    let releaseSecond: (() => void) | undefined;
    let calls = 0;
    const { host, events } = harness(
      {
        // Load 1 imports agent `one-1`; load 2 imports `one-2`, held open.
        "p.one": () => {
          calls += 1;
          const plugin = agentPlugin(`one-${calls}`, [{ id: "m", name: "M" }]);
          if (calls === 1) return Promise.resolve(plugin);
          return new Promise((resolve) => {
            releaseSecond = () => resolve(plugin);
          });
        },
      },
      { importMs: 5_000, modelsMs: 20, optionsMs: 20 },
    );
    host.handleLine(load(1));
    await host.idle();
    host.handleLine(load(2));
    await until(() => releaseSecond !== undefined);
    host.handleLine(JSON.stringify({ type: "agentResume", requestId: "r1", agentId: "one-1" }));
    await new Promise((resolve) => setTimeout(resolve, 20));

    // Load 2's imports are still running: load 1's plugins must not answer.
    expect(events.some((event) => event.requestId === "r1")).toBe(false);
    releaseSecond?.();
    await until(() => events.some((event) => event.requestId === "r1"));
    expect(events.find((event) => event.requestId === "r1")?.error).toBe("agent not found: one-1");
  });

  it("reports loadFailed instead of going silent when manifests cannot be resolved", async () => {
    const events: Event[] = [];
    const host = new PluginsHost({
      emit: (event) => events.push(event),
      resolveManifests: () => Promise.reject(new Error("disk on fire")),
      runLifecycles: () => Promise.resolve(),
    });
    host.handleLine(JSON.stringify({ type: "usageLimits", requestId: "r1" }));
    host.handleLine(load(4));
    await host.idle();
    await until(() => events.some((event) => event.requestId === "r1"));

    expect(events).toContainEqual({ type: "loadFailed", loadId: 4, error: "disk on fire" });
    expect(events.find((event) => event.requestId === "r1")?.error).toContain("disk on fire");
  });

  it("reuses the host's persisted catalog for an agent whose provider fails on a cold start", async () => {
    const dir = await mkdtemp(join(tmpdir(), "pragma-plugins-snapshot-"));
    const snapshot = join(dir, "plugin-catalog.json");
    const persisted = {
      id: "p.flaky.flaky",
      name: "flaky",
      pluginId: "p.flaky",
      scope: "global",
      root: "/home/user",
      models: [{ id: "m", name: "M" }],
      launch: { commands: [{ modelId: null, reasoningId: null, command: ["flaky"] }] },
    };
    await writeFile(snapshot, JSON.stringify({ catalog: { agents: [persisted] }, assets: {} }));
    const { host, events } = harness({
      "p.flaky": () =>
        Promise.resolve(
          agentPlugin("flaky", () => Promise.reject(new Error("failed to reach Pragma gateway"))),
        ),
    });
    host.handleLine(load(1, { catalogSnapshotPath: snapshot }));
    await host.idle();

    expect(agentIds(catalogs(events)[0])).toEqual(["p.flaky.flaky"]);
  });
});

describe("readSnapshot", () => {
  it("restores each asset's hash from its key and ignores a missing file", async () => {
    const dir = await mkdtemp(join(tmpdir(), "pragma-plugins-snapshot-"));
    const path = join(dir, "plugin-catalog.json");
    await writeFile(
      path,
      JSON.stringify({
        catalog: { agents: [] },
        assets: { abc: { path: "/x.svg", mime: "image/svg+xml", base64: "PHN2Zy8+" } },
      }),
    );
    expect((await readSnapshot(path))?.assets.abc?.hash).toBe("abc");
    expect(await readSnapshot(join(dir, "missing.json"))).toBeUndefined();
    expect(await readSnapshot(undefined)).toBeUndefined();
  });
});
