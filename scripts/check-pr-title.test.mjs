import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { titleProblem } from "./check-pr-title.mjs";

describe("titleProblem", () => {
  it("accepts conventional titles, with a scope or a breaking mark", () => {
    for (const title of ["feat: add a page", "fix(ui): crash on start", "feat(api)!: drop v1", "chore(deps): Bump serde from 1 to 2"]) {
      assert.equal(titleProblem(title), null, title);
    }
  });

  it("rejects what release-please would silently ignore", () => {
    for (const title of ["Add a page", "feat add a page", "feat:no space", "feat: ", "release: 0.2.0", "feature: x"]) {
      assert.notEqual(titleProblem(title), null, title);
    }
  });
});
