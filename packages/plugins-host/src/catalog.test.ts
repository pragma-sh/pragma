import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

import type { PluginContext, PluginDefinition } from "@pragma-sh/plugin";

import {
  ICON_MAX_BYTES,
  assembleCatalog,
  assembleWatchers,
  hashIcon,
  mimeForIcon,
  resolveModels,
  type ResolvedPlugin,
} from "./catalog";

const ctx = {} as PluginContext;

function tempIcon(name: string, contents: string): string {
  const dir = mkdtempSync(join(tmpdir(), "pragma-icons-"));
  const path = join(dir, name);
  writeFileSync(path, contents);
  return path;
}

describe("mimeForIcon", () => {
  it("maps known extensions", () => {
    expect(mimeForIcon("/x/a.svg")).toBe("image/svg+xml");
    expect(mimeForIcon("/x/a.PNG")).toBe("image/png");
    expect(mimeForIcon("/x/a.unknown")).toBe("application/octet-stream");
  });
});

describe("hashIcon", () => {
  it("hashes an icon and reports its mime", () => {
    const path = tempIcon("icon.svg", "<svg/>");
    const asset = hashIcon(path);
    expect(asset.mime).toBe("image/svg+xml");
    expect(asset.hash).toMatch(/^[0-9a-f]{64}$/);
    // The bytes ride along so serving never re-reads a path that may be gone.
    expect(Buffer.from(asset.base64, "base64").toString()).toBe("<svg/>");
    // Same content, same hash.
    expect(hashIcon(tempIcon("other.svg", "<svg/>")).hash).toBe(asset.hash);
  });

  it("rejects an icon over the cap", () => {
    const path = tempIcon("big.png", "x".repeat(ICON_MAX_BYTES + 1));
    expect(() => hashIcon(path)).toThrow(/cap/);
  });
});

describe("resolveModels", () => {
  it("returns a static model array", async () => {
    expect(await resolveModels({ models: [{ id: "m", name: "M" }] } as never, ctx)).toEqual([
      { id: "m", name: "M" },
    ]);
  });

  it("awaits an async model provider", async () => {
    const agent = { models: async () => [{ id: "async", name: "Async" }] } as never;
    expect(await resolveModels(agent, ctx)).toEqual([{ id: "async", name: "Async" }]);
  });
});

/** An agent definition whose model provider varies per test (flaky-provider fixtures). */
function flakyAgent(models: unknown, iconPath?: string): Record<string, unknown> {
  return {
    id: "flaky",
    name: "Flaky",
    ...(iconPath ? { iconPath } : {}),
    launch: { command: ["flaky"] },
    models,
    args: { model: (id: string) => ["--model", id] },
  };
}

function plugin(pluginId: string, definition: unknown, dir = "/plugins/one"): ResolvedPlugin {
  return {
    pluginId,
    scope: "global",
    root: "/plugins",
    dir,
    mainPath: join(dir, "plugin.mjs"),
    config: undefined,
    definition: definition as PluginDefinition,
  };
}

describe("assembleCatalog", () => {
  it("assembles agents with icon assets and skips failures", async () => {
    const iconPath = tempIcon("agent.svg", "<svg>a</svg>");
    const plugins: ResolvedPlugin[] = [
      plugin("p.one", {
        agents: [
          {
            id: "good",
            name: "Good",
            iconPath,
            launch: { command: ["good"] },
            excludeFeatures: ["questions", "subagents"],
            models: [{ id: "m", name: "M" }],
            args: { model: (id: string) => ["--model", id] },
          },
          {
            id: "bad",
            name: "Bad",
            iconPath: "/does/not/exist.svg",
            models: [],
          },
        ],
      }),
    ];
    const errors: string[] = [];
    const { catalog, assets } = await assembleCatalog(plugins, ctx, (_p, agentId) =>
      errors.push(agentId),
    );

    expect(errors).toEqual(["bad"]);
    expect(catalog.agents).toHaveLength(1);
    const [agent] = catalog.agents;
    expect(agent?.id).toBe("p.one.good");
    expect(agent?.pluginId).toBe("p.one");
    expect(agent?.excludeFeatures).toEqual(["questions", "subagents"]);
    expect(agent?.launch.commands).toEqual([
      { modelId: null, reasoningId: null, command: ["good"] },
      { modelId: "m", reasoningId: null, command: ["good", "--model", "m"] },
    ]);
    expect(agent?.icon?.hash).toMatch(/^[0-9a-f]{64}$/);
    expect(Object.keys(assets)).toEqual([agent?.icon?.hash]);
    expect(assets[agent!.icon!.hash]?.path).toBe(iconPath);
  });

  it("resolves a plugin-dir-relative icon path against the plugin directory", async () => {
    const iconPath = tempIcon("rel.svg", "<svg>rel</svg>");
    const dir = join(iconPath, "..");
    const plugins: ResolvedPlugin[] = [
      plugin(
        "p.rel",
        {
          agents: [
            {
              id: "rel",
              name: "Rel",
              iconPath: "rel.svg",
              launch: { command: ["rel"] },
              models: [],
              args: { model: () => [] },
            },
          ],
        },
        dir,
      ),
    ];
    const { catalog, assets } = await assembleCatalog(plugins, ctx);
    const hash = catalog.agents[0]?.icon?.hash;
    expect(hash).toMatch(/^[0-9a-f]{64}$/);
    expect(assets[hash!]?.path).toBe(join(dir, "rel.svg"));
  });

  it("falls back to the last-good entry when a model provider throws", async () => {
    const iconPath = tempIcon("flaky.svg", "<svg>flaky</svg>");
    const dir = join(iconPath, "..");
    const good = await assembleCatalog(
      [plugin("p.one", { agents: [flakyAgent([{ id: "m", name: "M" }], "flaky.svg")] }, dir)],
      ctx,
    );
    expect(good.catalog.agents).toHaveLength(1);

    const errors: string[] = [];
    const flaky = await assembleCatalog(
      [
        plugin(
          "p.one",
          {
            agents: [
              flakyAgent(async () => {
                throw new Error("exec failed");
              }, "flaky.svg"),
            ],
          },
          dir,
        ),
      ],
      ctx,
      (_p, agentId) => errors.push(agentId),
      good,
    );

    expect(errors).toEqual(["flaky"]);
    expect(flaky.catalog.agents).toEqual(good.catalog.agents);
    // The reused entry's icon asset rides along so the gateway keeps serving it.
    const hash = good.catalog.agents[0]?.icon?.hash;
    expect(flaky.assets[hash!]?.path).toBe(join(dir, "flaky.svg"));
  });

  it("falls back to the last-good entry when a model provider returns no models", async () => {
    const good = await assembleCatalog(
      [plugin("p.one", { agents: [flakyAgent([{ id: "m", name: "M" }])] })],
      ctx,
    );

    const errors: string[] = [];
    const empty = await assembleCatalog(
      [plugin("p.one", { agents: [flakyAgent(async () => [])] })],
      ctx,
      (_p, agentId) => errors.push(agentId),
      good,
    );

    expect(errors).toEqual(["flaky"]);
    expect(empty.catalog.agents).toEqual(good.catalog.agents);
  });

  it("still skips a failing agent when no last-good entry exists", async () => {
    const plugins: ResolvedPlugin[] = [
      plugin("p.one", {
        agents: [
          {
            id: "broken",
            name: "Broken",
            launch: { command: ["broken"] },
            models: async () => {
              throw new Error("exec failed");
            },
            args: { model: () => [] },
          },
        ],
      }),
    ];
    const { catalog } = await assembleCatalog(plugins, ctx, () => {}, {
      catalog: { agents: [] },
      assets: {},
    });
    expect(catalog.agents).toEqual([]);
  });

  it("does not wait on a model provider that never answers", async () => {
    const hung = {
      id: "hung",
      name: "Hung",
      launch: { command: ["hung"] },
      models: () => new Promise(() => {}),
      args: { model: () => [] },
    };
    const fine = {
      id: "fine",
      name: "Fine",
      launch: { command: ["fine"] },
      models: [{ id: "m", name: "M" }],
      args: { model: () => [] },
    };
    const plugins = [plugin("p.budget", { agents: [hung, fine] })];
    const errors: string[] = [];
    const cold = await assembleCatalog(
      plugins,
      ctx,
      (_p, agentId) => errors.push(agentId),
      undefined,
      {
        modelsMs: 10,
      },
    );
    expect(cold.catalog.agents.map((agent) => agent.id)).toEqual(["p.budget.fine"]);
    expect(cold.failures).toBe(1);
    expect(errors).toEqual(["hung"]);
    expect(cold.pending).toBeInstanceOf(Promise);

    // With a last-good entry, the overrun reuses it instead of dropping the agent.
    const previous = {
      catalog: {
        agents: [
          {
            id: "p.budget.hung",
            name: "Hung",
            pluginId: "p.budget",
            scope: "global" as const,
            root: "/project",
            models: [{ id: "old", name: "Old" }],
            launch: { commands: [] },
          },
        ],
      },
      assets: {},
    };
    const warm = await assembleCatalog(plugins, ctx, () => {}, previous, { modelsMs: 10 });
    expect(warm.catalog.agents.map((agent) => agent.id)).toEqual([
      "p.budget.hung",
      "p.budget.fine",
    ]);
  });

  it("joins a model provider still running instead of invoking it again", async () => {
    let calls = 0;
    let release: ((models: { id: string; name: string }[]) => void) | undefined;
    const slow = {
      id: "joined",
      name: "Joined",
      launch: { command: ["joined"] },
      models: () => {
        calls += 1;
        return new Promise((resolve) => {
          release = resolve;
        });
      },
      args: { model: () => [] },
    };
    const plugins = [plugin("p.join", { agents: [slow] })];
    await assembleCatalog(plugins, ctx, () => {}, undefined, { modelsMs: 5 });
    await assembleCatalog(plugins, ctx, () => {}, undefined, { modelsMs: 5 });
    expect(calls).toBe(1);

    release?.([{ id: "m", name: "M" }]);
    const after = await assembleCatalog(plugins, ctx, () => {}, undefined, { modelsMs: 5_000 });
    expect(after.catalog.agents[0]?.models).toEqual([{ id: "m", name: "M" }]);
  });

  it("resolves model providers concurrently while preserving agent order", async () => {
    let releaseFirst: (() => void) | undefined;
    let secondStarted = false;
    const plugins: ResolvedPlugin[] = [
      plugin("p.one", {
        agents: [
          {
            id: "first",
            name: "First",
            launch: { command: ["first"] },
            args: { model: () => [] },
            models: () =>
              new Promise((resolve) => {
                releaseFirst = () => resolve([]);
              }),
          },
          {
            id: "second",
            name: "Second",
            launch: { command: ["second"] },
            args: { model: () => [] },
            models: async () => {
              secondStarted = true;
              return [];
            },
          },
        ],
      }),
    ];

    const result = assembleCatalog(plugins, ctx);

    expect(secondStarted).toBe(true);
    releaseFirst?.();
    expect((await result).catalog.agents.map((agent) => agent.id)).toEqual([
      "p.one.first",
      "p.one.second",
    ]);
  });
});

describe("agent launch options", () => {
  it("publishes modes, permission modes, and slash commands with their launch args", async () => {
    const plugins: ResolvedPlugin[] = [
      plugin("p.one", {
        agents: [
          {
            id: "opts",
            name: "Opts",
            launch: { command: ["opts"] },
            models: [],
            modes: [{ id: "build", name: "Build" }],
            permissionModes: async () => [
              { id: "auto", name: "Auto" },
              { id: "ask", name: "Ask" },
            ],
            slashCommands: async () => [{ name: "review", description: "Review" }],
            args: {
              model: () => [],
              mode: (id: string) => ["--agent", id],
              permissionMode: (id: string) => (id === "auto" ? ["--yolo"] : []),
              slashCommand: (name: string) => `/prompts:${name}`,
            },
          },
        ],
      }),
    ];
    const [agent] = (await assembleCatalog(plugins, ctx)).catalog.agents;
    expect(agent?.modes).toEqual([{ id: "build", name: "Build" }]);
    expect(agent?.permissionModes?.map((mode) => mode.id)).toEqual(["auto", "ask"]);
    expect(agent?.slashCommands).toEqual([
      { name: "review", description: "Review", invocation: "/prompts:review" },
    ]);
    expect(agent?.launch.modeArgs).toEqual([{ id: "build", args: ["--agent", "build"] }]);
    expect(agent?.launch.permissionModeArgs).toEqual([
      { id: "auto", args: ["--yolo"] },
      { id: "ask", args: [] },
    ]);
  });

  it("falls back to last-good options when discovery overruns its budget", async () => {
    const slow = {
      id: "slow",
      name: "Slow",
      launch: { command: ["slow"] },
      models: [{ id: "m", name: "M" }],
      permissionModes: [{ id: "auto", name: "Auto" }],
      slashCommands: () => new Promise(() => {}),
      args: { model: () => [], permissionMode: () => ["--yolo"] },
    };
    const plugins = [plugin("p.one", { agents: [slow] })];
    const cold = await assembleCatalog(plugins, ctx, () => {}, undefined, 10);
    expect(cold.catalog.agents[0]?.slashCommands).toBeUndefined();
    expect(cold.catalog.agents[0]?.launch.permissionModeArgs).toEqual([
      { id: "auto", args: ["--yolo"] },
    ]);
    const previous = {
      ...cold,
      catalog: {
        agents: [
          {
            ...cold.catalog.agents[0]!,
            slashCommands: [{ name: "fix", invocation: "$fix", description: null }],
          },
        ],
      },
    };
    const warm = await assembleCatalog(plugins, ctx, () => {}, previous, 10);
    expect(warm.catalog.agents[0]?.slashCommands).toEqual([{ name: "fix", invocation: "$fix" }]);
  });

  it("uses options that finished after the budget on the next load", async () => {
    let calls = 0;
    const eventually = {
      id: "eventually",
      name: "Eventually",
      launch: { command: ["eventually"] },
      models: [{ id: "m", name: "M" }],
      permissionModes: [],
      slashCommands: async () => {
        calls += 1;
        await new Promise((resolve) => setTimeout(resolve, calls === 1 ? 30 : 10_000));
        return [{ name: "late" }];
      },
      args: { model: () => [], permissionMode: () => [] },
    };
    const plugins = [plugin("p.late", { agents: [eventually] })];
    const first = await assembleCatalog(plugins, ctx, () => {}, undefined, 5);
    expect(first.catalog.agents[0]?.slashCommands).toBeUndefined();
    expect(first.pending).toBeInstanceOf(Promise);
    await first.pending;
    const second = await assembleCatalog(plugins, ctx, () => {}, undefined, 5);
    expect(second.catalog.agents[0]?.slashCommands).toEqual([
      { name: "late", invocation: "/late" },
    ]);
    // The second slow resolution overran too, so a follow-up is still announced.
    expect(second.pending).toBeInstanceOf(Promise);
  });

  it("omits option lists an agent does not declare", async () => {
    const [agent] = (
      await assembleCatalog(
        [plugin("p.one", { agents: [flakyAgent([{ id: "m", name: "M" }])] })],
        ctx,
      )
    ).catalog.agents;
    expect(agent?.slashCommands).toBeUndefined();
    expect(agent?.launch.modeArgs).toBeUndefined();
  });

  it("marks an agent resumable only when it declares a resume callback", async () => {
    const plugins: ResolvedPlugin[] = [
      plugin("p.one", {
        agents: [
          {
            id: "resumable",
            name: "Resumable",
            launch: { command: ["resumable"], resume: () => ["resumable", "--resume"] },
            models: [],
            args: { model: () => [] },
          },
          {
            id: "plain",
            name: "Plain",
            launch: { command: ["plain"] },
            models: [],
            args: { model: () => [] },
          },
        ],
      }),
    ];
    const { catalog } = await assembleCatalog(plugins, ctx);
    expect(catalog.agents.find((agent) => agent.id === "p.one.resumable")?.supportsResume).toBe(
      true,
    );
    expect(
      catalog.agents.find((agent) => agent.id === "p.one.plain")?.supportsResume,
    ).toBeUndefined();
  });
});

describe("assembleWatchers", () => {
  it("flattens plugin watcher declarations with their bundle path and config", () => {
    const plugins: ResolvedPlugin[] = [
      {
        ...plugin("p.one", { watchers: [{ agent: "one", watch: () => {} }] }),
        config: { approveKeys: "y" },
      },
      plugin("p.none", { agents: [] }),
    ];
    expect(assembleWatchers(plugins)).toEqual([
      {
        pluginId: "p.one",
        agentId: "p.one.one",
        watcherAgent: "one",
        // Built with `join`, like the `plugin()` helper: a hardcoded
        // "/plugins/one/plugin.mjs" is `\plugins\one\plugin.mjs` on Windows.
        mainPath: join("/plugins/one", "plugin.mjs"),
        config: { approveKeys: "y" },
      },
    ]);
  });
});

describe("assembleCatalog project scoping", () => {
  it("resolves each plugin's models against its own root and records the scope", async () => {
    const seen: Record<string, string | undefined> = {};
    const projectPlugin: ResolvedPlugin = {
      ...plugin("p.project", {
        agents: [
          {
            id: "scoped",
            name: "Scoped",
            launch: { command: ["scoped"] },
            models: (context: PluginContext) => {
              seen["p.project"] = context.project?.path;
              return [{ id: "m", name: "M" }];
            },
            args: { model: (id: string) => ["--model", id] },
          },
        ],
        watchers: [{ agent: "scoped", start: () => ({ stop: () => {} }) }],
      }),
      scope: "project",
      root: "/repos/beta",
    };
    const globalPlugin: ResolvedPlugin = {
      ...plugin("p.global", {
        agents: [
          {
            id: "shared",
            name: "Shared",
            launch: { command: ["shared"] },
            models: (context: PluginContext) => {
              seen["p.global"] = context.project?.path;
              return [{ id: "m", name: "M" }];
            },
            args: { model: (id: string) => ["--model", id] },
          },
        ],
      }),
      scope: "global",
      root: "/home/user",
    };

    const result = await assembleCatalog(
      [projectPlugin, globalPlugin],
      (resolved) =>
        ({
          pluginId: resolved.pluginId,
          config: undefined,
          project:
            resolved.scope === "project"
              ? { id: resolved.root, name: resolved.root, path: resolved.root }
              : { id: "/repos/alpha", name: "alpha", path: "/repos/alpha" },
          sdk: {},
          notify: () => {},
        }) as unknown as PluginContext,
    );

    expect(seen["p.project"]).toBe("/repos/beta");
    expect(seen["p.global"]).toBe("/repos/alpha");
    const scoped = result.catalog.agents.find((agent) => agent.id === "p.project.scoped");
    expect(scoped?.scope).toBe("project");
    expect(scoped?.root).toBe("/repos/beta");
    expect(scoped?.runtimeAgentId).toBe("scoped");
    const shared = result.catalog.agents.find((agent) => agent.id === "p.global.shared");
    expect(shared?.scope).toBe("global");
    expect(shared?.runtimeAgentId).toBeUndefined();
  });
});
