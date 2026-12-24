import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { buildLatest } from "./make-latest-json.mjs";

const base = { version: "0.2.0", tag: "v0.2.0", repo: "To-Recomp/launcher", pubDate: "2026-11-22T12:00:00.000Z" };

describe("buildLatest", () => {
  it("lists each signed platform with its download URL and signature", () => {
    const latest = buildLatest({
      ...base,
      signatures: {
        "To-Recomp-Launcher_0.2.0_linux-x86_64.AppImage": "sig-linux\n",
        "To-Recomp-Launcher_0.2.0_windows-x86_64-setup.exe": "sig-win\n",
        "something-else.zip": "ignored",
      },
    });
    assert.deepEqual(latest, {
      version: "0.2.0",
      notes: "https://github.com/To-Recomp/launcher/releases/tag/v0.2.0",
      pub_date: "2026-11-22T12:00:00.000Z",
      platforms: {
        "linux-x86_64": {
          signature: "sig-linux",
          url: "https://github.com/To-Recomp/launcher/releases/download/v0.2.0/To-Recomp-Launcher_0.2.0_linux-x86_64.AppImage",
        },
        "windows-x86_64": {
          signature: "sig-win",
          url: "https://github.com/To-Recomp/launcher/releases/download/v0.2.0/To-Recomp-Launcher_0.2.0_windows-x86_64-setup.exe",
        },
      },
    });
  });

  it("returns nothing when no asset is signed", () => {
    assert.equal(buildLatest({ ...base, signatures: {} }), null);
  });

  it("fails loudly from the command line instead of writing an empty latest.json", () => {
    const dir = mkdtempSync(join(tmpdir(), "assets-"));
    writeFileSync(join(dir, "To-Recomp-Launcher_0.2.0_linux-x86_64.AppImage"), "binary");
    const run = spawnSync(
      "node",
      [join(import.meta.dirname, "make-latest-json.mjs"), "--version", "0.2.0", "--tag", "v0.2.0", "--repo", "a/b", "--dir", dir],
      { encoding: "utf8" },
    );
    assert.equal(run.status, 3);
    assert.equal(run.stdout, "");

    writeFileSync(join(dir, "To-Recomp-Launcher_0.2.0_linux-x86_64.AppImage.sig"), "sig\n");
    const out = execFileSync(
      "node",
      [join(import.meta.dirname, "make-latest-json.mjs"), "--version", "0.2.0", "--tag", "v0.2.0", "--repo", "a/b", "--dir", dir],
      { encoding: "utf8" },
    );
    assert.equal(JSON.parse(out).platforms["linux-x86_64"].signature, "sig");
  });
});
