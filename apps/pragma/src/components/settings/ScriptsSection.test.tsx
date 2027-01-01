import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const readProjectScriptsFile = vi.hoisted(() => vi.fn());
const writeProjectScriptsFile = vi.hoisted(() => vi.fn(async () => {}));

vi.mock("@/lib/tauri", () => ({ readProjectScriptsFile, writeProjectScriptsFile }));
vi.mock("sonner", () => ({ toast: { error: vi.fn() } }));

import { ProjectScriptsSection } from "./ScriptsSection";

const FILE = {
  setup: ["bun install"],
  teardown: ["docker compose down"],
  runScripts: { run: { command: [{ left: "bun dev", right: "bun test --watch" }] } },
};

describe("ProjectScriptsSection", () => {
  beforeEach(() => {
    writeProjectScriptsFile.mockClear();
    readProjectScriptsFile.mockResolvedValue({
      exists: true,
      contents: JSON.stringify(FILE),
      path: "/repo/.pragma/scripts.json",
    });
  });

  it("saves one list and keeps the rest of the file as written", async () => {
    await act(async () => {
      render(<ProjectScriptsSection projectId="p" projectName="repo" />);
    });
    const setup = screen.getByDisplayValue("bun install");

    fireEvent.change(setup, { target: { value: "bun install\n\n  cargo fetch  " } });
    await act(async () => {
      fireEvent.blur(setup);
    });

    expect(writeProjectScriptsFile).toHaveBeenCalledTimes(1);
    const [projectId, contents] = writeProjectScriptsFile.mock.calls[0] as unknown as [
      string,
      string,
    ];
    expect(projectId).toBe("p");
    expect(JSON.parse(contents)).toEqual({ ...FILE, setup: ["bun install", "cargo fetch"] });
  });

  it("drops a list's key when it is cleared", async () => {
    await act(async () => {
      render(<ProjectScriptsSection projectId="p" projectName="repo" />);
    });
    const teardown = screen.getByDisplayValue("docker compose down");

    fireEvent.change(teardown, { target: { value: "  " } });
    await act(async () => {
      fireEvent.blur(teardown);
    });

    expect(writeProjectScriptsFile).toHaveBeenCalledTimes(1);
    const contents = (writeProjectScriptsFile.mock.calls[0] as unknown as [string, string])[1];
    expect(JSON.parse(contents)).not.toHaveProperty("teardown");
  });

  it("keeps an edit made the moment the lists appear", async () => {
    let resolveRead!: (document: unknown) => void;
    readProjectScriptsFile.mockReturnValue(new Promise((resolve) => (resolveRead = resolve)));
    render(<ProjectScriptsSection projectId="p" projectName="repo" />);

    // Outside `act`, React commits before it runs effects, as in the real app.
    // The observer hands over the textarea inside that gap.
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", false);
    let teardown: HTMLTextAreaElement;
    try {
      teardown = await new Promise<HTMLTextAreaElement>((resolve) => {
        new MutationObserver((_, observer) => {
          const element = document.querySelector<HTMLTextAreaElement>("#project-scripts-teardown");
          if (!element) return;
          observer.disconnect();
          resolve(element);
        }).observe(document.body, { childList: true, subtree: true });
        resolveRead({ exists: true, contents: JSON.stringify(FILE), path: "x" });
      });
    } finally {
      vi.unstubAllGlobals();
    }
    fireEvent.change(teardown, { target: { value: "docker compose stop" } });

    expect(teardown).toHaveValue("docker compose stop");
    await act(async () => {
      fireEvent.blur(teardown);
    });
    expect(writeProjectScriptsFile).toHaveBeenCalledTimes(1);
  });

  it("shows a broken file instead of offering to overwrite it", async () => {
    readProjectScriptsFile.mockResolvedValue({ exists: true, contents: "{ nope", path: "x" });

    await act(async () => {
      render(<ProjectScriptsSection projectId="p" projectName="repo" />);
    });

    expect(screen.getByText("scripts.json needs attention")).toBeInTheDocument();
    expect(screen.queryByRole("textbox")).toBeNull();
  });
});
