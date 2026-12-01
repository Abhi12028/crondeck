import { test } from "node:test";
import assert from "node:assert/strict";
import { shq, cronEscape, slugify } from "../src/lib/types.ts";

test("shell quoting keeps ~ expanding", () => {
  assert.equal(shq("~/workspace"), "~/workspace");
  assert.equal(shq("~/My Files"), `"$HOME"/'My Files'`);
  assert.equal(shq("/mnt/it's here"), `'/mnt/it'\\''s here'`);
});

test("percent signs are escaped once", () => {
  assert.equal(cronEscape("date +%F_%H%M"), "date +\\%F_\\%H\\%M");
  assert.equal(cronEscape("date +\\%F"), "date +\\%F");
});

test("slugs", () => {
  assert.equal(slugify("Back up workspace!"), "back-up-workspace");
  assert.equal(slugify("***"), "job");
});
