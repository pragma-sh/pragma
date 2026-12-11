/**
 * The `pragma-plugins` command loop, separated from the process wiring in
 * `cli.ts` so the load/request coordination is unit-testable.
 *
 * Three rules keep one bad plugin from starving the host:
 * - every plugin import and every async provider runs under a budget, so a
 *   load always publishes (a plugin that hangs or throws is left out, logged);
 * - loads run one at a time and a load superseded by a newer one is skipped,
 *   so a burst of reloads never stacks up behind a slow one;
 * - correlated requests (`usageLimits`, `accounts`, `agentResume`) run beside
 *   the load queue and wait only for the plugin *imports*, never for model
 *   providers.
 */
import { readFile, stat } from "node:fs/promises";

import type { PluginContext, PluginDefinition } from "@pragma-sh/plugin";
import { PragmaClient } from "@pragma-sh/sdk";
import { freshImportSpecifier } from "@pragma-sh/sidecar-kit";

import { handleAccountsOp, type AccountsOp } from "./accounts";
import {
  assembleCatalog,
  assembleWatchers,
  type CatalogBudgets,
  type CatalogResult,
  type IconAsset,
  type ResolvedPlugin,
} from "./catalog";
import { runPluginLifecycles } from "./lifecycle";
import { resolveManifests, type ResolvedManifest } from "./manifest";
import { resolveAgentResume, type AgentResumeQuery } from "./resume";
import { loadUsageLimits } from "./usage-limits";

/** A `load` command: the full input of one catalog assembly. */
export interface LoadCommand {
  type: "load";
  /** Host-assigned id echoed on the resulting `catalog` / `loadFailed` event. */
  loadId?: number;
  roots?: string[];
  gatewayUrl: string;
  gatewayToken: string;
  stateDir: string;
  serverBootId: string;
  /**
   * The host's persisted last-good catalog. Read once, as the fallback for
   * flaky providers, when this process has not assembled a catalog yet.
   */
  catalogSnapshotPath?: string;
}

interface UsageLimitsCommand {
  type: "usageLimits";
  requestId: string;
  pluginId?: string;
}

type AccountsCommand = { type: "accounts"; requestId: string } & AccountsOp;

type AgentResumeCommand = { type: "agentResume"; requestId: string } & AgentResumeQuery;

type Command = LoadCommand | UsageLimitsCommand | AccountsCommand | AgentResumeCommand;

/** The plugins (and the client they talk to) of the most recent import. */
interface LoadedState {
  plugins: ResolvedPlugin[];
  sdk: PragmaClient;
  root?: string;
}

/** Time budgets for one load, in milliseconds. */
export interface HostBudgets extends CatalogBudgets {
  /** One plugin bundle's `import()`. */
  importMs?: number;
}

/** Everything the host touches outside itself, injectable for tests. */
export interface HostDeps {
  emit: (event: Record<string, unknown>) => void;
  home?: string;
  budgets?: HostBudgets;
  resolveManifests?: (home: string, roots: string[]) => Promise<ResolvedManifest[]>;
  importPlugin?: (manifest: ResolvedManifest) => Promise<PluginDefinition | undefined>;
  runLifecycles?: typeof runPluginLifecycles;
}

/**
 * Static agent definitions must be available while the gateway discovery file
 * is still being written. Dynamic model providers fail individually, and the
 * host re-sends `load` with real credentials once the gateway publishes them.
 */
const UNAVAILABLE_GATEWAY_URL = "http://127.0.0.1:0";
const UNAVAILABLE_GATEWAY_TOKEN = "unavailable";

/**
 * How long one plugin bundle's import may take. An import is top-level module
 * code, so a bundle awaiting something that never settles would otherwise
 * hold the load (and the queue behind it) forever.
 */
const IMPORT_BUDGET_MS = 10_000;

/** The host's command loop: feed it stdin lines with {@link PluginsHost.handleLine}. */
export class PluginsHost {
  private loaded: LoadedState | undefined;
  /** Why the most recent import failed outright, when it did. */
  private loadError: string | undefined;
  /** Requests waiting for the latest load's imports to finish. */
  private readyWaiters: (() => void)[] = [];
  /** The `loadSeq` whose imports `loaded` / `loadError` reflect (0: none yet). */
  private importedSeq = 0;
  /** Last successfully assembled catalog, the fallback for flaky providers. */
  private lastCatalog: CatalogResult | undefined;
  private queue: Promise<void> = Promise.resolve();
  /** Counts received `load` commands; a queued load runs only while it is the latest. */
  private loadSeq = 0;
  private lifecycleQueue: Promise<void> = Promise.resolve();

  constructor(private readonly deps: HostDeps) {}

  /** Handles one NDJSON command line. */
  handleLine(line: string): void {
    let command: Command;
    try {
      command = JSON.parse(line) as Command;
    } catch (error) {
      this.emitError(error);
      return;
    }
    switch (command.type) {
      case "load": {
        const seq = ++this.loadSeq;
        this.enqueue(() => (seq === this.loadSeq ? this.runLoad(command, seq) : undefined));
        return;
      }
      // Correlated requests shell out to harness CLIs that take seconds; they
      // run beside the load queue so a slow load never stalls a launch's env
      // lookup, a resume's argv, or `agent verify`.
      case "accounts":
        void this.answer("accountsResult", command.requestId, (state) =>
          handleAccountsOp(state.plugins, state.sdk, command),
        );
        return;
      case "agentResume":
        void this.answer("agentResumeResult", command.requestId, (state) =>
          resolveAgentResume(state.plugins, state.sdk, command),
        );
        return;
      case "usageLimits":
        void this.answer("usageLimits", command.requestId, (state) =>
          loadUsageLimits(state.plugins, state.sdk, state.root, command.pluginId),
        );
        return;
      default:
        this.emitError(`unknown command: ${(command as { type?: unknown }).type}`);
    }
  }

  /** Resolves once the current queue (loads and their follow-ups) has drained. */
  async idle(): Promise<void> {
    const current = this.queue;
    await current;
    if (current !== this.queue) await this.idle();
  }

  private enqueue(work: () => Promise<void> | undefined): void {
    this.queue = this.queue.then(async () => {
      try {
        await work();
      } catch (error) {
        this.emitError(error);
      }
      return undefined;
    });
  }

  private emitError(error: unknown): void {
    this.deps.emit({ type: "error", error: describe(error) });
  }

  private log(pluginId: string, message: string): void {
    this.deps.emit({ type: "log", pluginId, level: "error", message });
  }

  /**
   * Runs one load: import plugins (each bounded), then assemble and publish.
   * Any failure still answers the host — a catalog, or `loadFailed` — so it
   * never waits out its timeout on a load that already died.
   */
  private async runLoad(command: LoadCommand, seq: number, followUp = false): Promise<void> {
    const loadId = command.loadId;
    const state = await this.importLatest(command, seq);
    if (!state) return;
    try {
      const previous = this.lastCatalog ?? (await readSnapshot(command.catalogSnapshotPath));
      const roots = command.roots ?? [];
      const catalog = await assembleCatalog(
        state.plugins,
        // Each plugin resolves its async model providers against its *own*
        // project root; a global plugin falls back to the primary root.
        (plugin) =>
          contextFor(
            state.sdk,
            plugin.pluginId,
            plugin.scope === "project" ? plugin.root : roots[0],
            this.deps.emit,
          ),
        (pluginId, agentId, error) => this.log(pluginId, `agent ${agentId}: ${describe(error)}`),
        previous,
        this.deps.budgets ?? {},
      );
      if (seq !== this.loadSeq) return;
      this.lastCatalog = catalog;
      this.deps.emit({
        type: "catalog",
        loadId,
        catalog: catalog.catalog,
        assets: catalog.assets,
        watchers: assembleWatchers(state.plugins),
        failures: (catalog.failures ?? 0) + state.importFailures,
      });
      this.scheduleLifecycles(command, state);
      if (!followUp) this.scheduleFollowUp(command, seq, catalog.pending);
    } catch (error) {
      this.deps.emit({ type: "loadFailed", loadId, error: describe(error) });
    }
  }

  /**
   * Imports a load's plugins and makes them what requests see, or `undefined`
   * when it failed (reported as `loadFailed`) or a newer load superseded it.
   * A superseded load's plugins carry its old settings and gateway credentials,
   * so requests never see them, and its provider work is skipped so the newer
   * load starts sooner.
   */
  private async importLatest(
    command: LoadCommand,
    seq: number,
  ): Promise<(LoadedState & { importFailures: number }) | undefined> {
    let state: LoadedState & { importFailures: number };
    try {
      state = await this.importPlugins(command);
    } catch (error) {
      if (seq !== this.loadSeq) return undefined;
      this.loadError = describe(error);
      this.importedSeq = seq;
      this.wakeReadyWaiters();
      this.deps.emit({ type: "loadFailed", loadId: command.loadId, error: this.loadError });
      return undefined;
    }
    if (seq !== this.loadSeq) return undefined;
    this.loaded = state;
    this.loadError = undefined;
    this.importedSeq = seq;
    this.wakeReadyWaiters();
    return state;
  }

  private async importPlugins(
    command: LoadCommand,
  ): Promise<LoadedState & { importFailures: number }> {
    const roots = command.roots ?? [];
    const sdk = new PragmaClient({
      baseUrl: command.gatewayUrl || UNAVAILABLE_GATEWAY_URL,
      token: command.gatewayToken || UNAVAILABLE_GATEWAY_TOKEN,
    });
    const manifests = await (this.deps.resolveManifests ?? resolveManifests)(
      this.deps.home ?? process.env.HOME ?? "",
      roots,
    );
    const importMs = this.deps.budgets?.importMs ?? IMPORT_BUDGET_MS;
    let importFailures = 0;
    const plugins = await Promise.all(
      manifests.map(async (manifest) => {
        const outcome = await this.importOne(manifest, importMs);
        if (outcome === "failed") importFailures += 1;
        return outcome === "failed" ? undefined : outcome;
      }),
    );
    return {
      plugins: plugins.filter((plugin): plugin is ResolvedPlugin => plugin !== undefined),
      sdk,
      root: roots[0],
      importFailures,
    };
  }

  /** One plugin, or `"failed"` (logged) when its import throws or overruns its budget. */
  private async importOne(
    manifest: ResolvedManifest,
    budgetMs: number,
  ): Promise<ResolvedPlugin | undefined | "failed"> {
    const importPlugin = this.deps.importPlugin ?? importBundle;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const overdue = new Promise<"overdue">((resolve) => {
      timer = setTimeout(() => resolve("overdue"), budgetMs);
    });
    try {
      const definition = await Promise.race([importPlugin(manifest), overdue]);
      if (definition === "overdue") {
        this.log(manifest.pluginId, `import did not finish within ${budgetMs}ms; skipped`);
        return "failed";
      }
      return definition
        ? {
            pluginId: manifest.pluginId,
            scope: manifest.scope,
            root: manifest.root,
            dir: manifest.dir,
            mainPath: manifest.mainPath,
            config: manifest.config,
            definition,
          }
        : undefined;
    } catch (error) {
      this.log(manifest.pluginId, `import failed: ${describe(error)}`);
      return "failed";
    } finally {
      clearTimeout(timer);
    }
  }

  /**
   * Work that overran its budget finishes in the background; reload once it
   * has (a single follow-up, same load id), unless a newer load superseded it.
   */
  private scheduleFollowUp(command: LoadCommand, seq: number, pending?: Promise<void>): void {
    void pending?.then(() => {
      if (seq === this.loadSeq) {
        this.enqueue(() => (seq === this.loadSeq ? this.runLoad(command, seq, true) : undefined));
      }
      return undefined;
    });
  }

  private scheduleLifecycles(command: LoadCommand, state: LoadedState): void {
    const run = this.deps.runLifecycles ?? runPluginLifecycles;
    this.lifecycleQueue = this.lifecycleQueue.then(async () => {
      try {
        await run(
          state.plugins,
          state.sdk,
          state.root,
          command.stateDir,
          command.serverBootId,
          (pluginId, hook, error) => this.log(pluginId, `${hook}: ${describe(error)}`),
        );
      } catch (error) {
        this.log("pragma.lifecycle", describe(error));
      }
      return undefined;
    });
  }

  /**
   * The loaded plugins, waiting for the *latest* received load's imports (never
   * its model providers): a request that arrives mid-reload must not run
   * against the previous load's plugins or gateway credentials.
   */
  private async ready(): Promise<LoadedState> {
    if (this.loadSeq === 0 || this.importedSeq !== this.loadSeq) {
      await new Promise<void>((resolve) => this.readyWaiters.push(resolve));
      // Another load may have arrived meanwhile: wait for that one too.
      return this.ready();
    }
    if (this.loadError === undefined && this.loaded) return this.loaded;
    throw new Error(`plugin catalog failed to load: ${this.loadError ?? "unknown error"}`);
  }

  private wakeReadyWaiters(): void {
    const waiters = this.readyWaiters;
    this.readyWaiters = [];
    for (const wake of waiters) wake();
  }

  /** Answers one correlated request with `{ value }` / `{ providers }` or `{ error }`. */
  private async answer(
    type: "accountsResult" | "agentResumeResult" | "usageLimits",
    requestId: string,
    work: (state: LoadedState) => Promise<unknown>,
  ): Promise<void> {
    try {
      const value = (await work(await this.ready())) ?? null;
      this.deps.emit(
        type === "usageLimits" ? { type, requestId, providers: value } : { type, requestId, value },
      );
    } catch (error) {
      this.deps.emit({ type, requestId, error: describe(error) });
    }
  }
}

function contextFor(
  sdk: PragmaClient,
  pluginId: string,
  root: string | undefined,
  emit: HostDeps["emit"],
): PluginContext {
  return {
    pluginId,
    config: undefined,
    project: root ? { id: root, name: root, path: root } : null,
    sdk,
    notify: (message, options) => emit({ type: "log", pluginId, message, level: options?.variant }),
  };
}

/** The message of a thrown value, whatever was thrown. */
function describe(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

async function importBundle(manifest: ResolvedManifest): Promise<PluginDefinition | undefined> {
  const imported = (await import(await bundleImportUrl(manifest.mainPath))) as {
    default?: PluginDefinition;
  };
  return imported.default;
}

/**
 * The import specifier for a plugin bundle, versioned by its mtime. The sidecar
 * is long-lived and `reload` re-imports every bundle; without cache-busting the
 * ESM module cache keeps serving the bytes from the first import after the
 * bundle is rebuilt on disk (see `freshImportSpecifier` for why a `file:` URL
 * cannot carry the version).
 */
async function bundleImportUrl(mainPath: string): Promise<string> {
  try {
    return freshImportSpecifier(mainPath, (await stat(mainPath)).mtimeMs);
  } catch {
    // A missing bundle fails at import() below with the real error.
    return mainPath;
  }
}

/**
 * The host's persisted last-good catalog as a fallback {@link CatalogResult},
 * or `undefined` when there is none or it is unreadable. The host stores each
 * asset keyed by hash without repeating the hash inside it.
 */
export async function readSnapshot(path: string | undefined): Promise<CatalogResult | undefined> {
  if (!path) return undefined;
  try {
    const parsed = JSON.parse(await readFile(path, "utf8")) as {
      catalog?: CatalogResult["catalog"];
      assets?: Record<string, Omit<IconAsset, "hash">>;
    };
    if (!parsed.catalog || !Array.isArray(parsed.catalog.agents)) return undefined;
    const assets: Record<string, IconAsset> = {};
    for (const [hash, asset] of Object.entries(parsed.assets ?? {})) {
      assets[hash] = { ...asset, hash };
    }
    return { catalog: parsed.catalog, assets };
  } catch {
    return undefined;
  }
}
