import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { collect, covered, licenseFiles, rustNotices, shippedCrates } from "./licenses.mjs";

const MIT = readFileSync(
  join(import.meta.dirname, "..", "assets", "licenses", "webview2-com.txt"),
  "utf8",
);
const MPL = readFileSync(
  join(import.meta.dirname, "..", "assets", "licenses", "mpl-2.0.txt"),
  "utf8",
);

/** A package folder holding `files`. */
function folder(files) {
  const dir = mkdtempSync(join(tmpdir(), "grace licenses "));
  for (const [name, text] of Object.entries(files)) {
    mkdirSync(dirname(join(dir, name)), { recursive: true });
    writeFileSync(join(dir, name), text);
  }
  return dir;
}
const crate = (name, license, files) => ({
  kind: "engine",
  name,
  version: "1.0.0",
  license,
  dir: folder(files),
});

test("a package with its license text is listed with it", () => {
  const { packages, texts, problems } = collect([crate("a", "MIT", { LICENSE: MIT })], []);
  assert.deepEqual(problems, []);
  assert.deepEqual(packages, [
    { kind: "engine", name: "a", version: "1.0.0", license: "MIT", texts: [0] },
  ]);
  assert.equal(texts[0], MIT.trim());
});

test("a package without a text is a problem that names it", () => {
  const { problems } = collect([crate("a", "MIT", { "README.md": MIT })], []);
  assert.equal(problems.length, 1);
  assert.match(problems[0], /a 1\.0\.0.*MIT/);
});

test("a file that only names the license doesn't count as its text", () => {
  const { problems } = collect([crate("a", "MIT", { LICENSE: "MIT OR Apache-2.0" })], []);
  assert.equal(problems.length, 1);
});

test("either license of a choice will do, but both of a pair are needed", () => {
  assert.equal(covered("MIT OR Apache-2.0", [MIT]), true);
  assert.equal(covered("MIT/Apache-2.0", [MIT]), true);
  assert.equal(covered("MIT AND BSD-3-Clause", [MIT]), false);
  assert.equal(covered("(MIT OR Apache-2.0) AND Unicode-3.0", [MIT]), false);
  assert.equal(covered("Unicode-3.0 AND (MIT OR Apache-2.0)", [MIT]), false);
  assert.equal(covered("Apache-2.0 WITH LLVM-exception OR MIT", [MIT]), true);
});

test("a license the script doesn't know, or none at all, isn't covered", () => {
  assert.equal(covered("Made-Up-1.0", [MIT]), false);
  assert.equal(covered(null, [MIT]), false);
});

test("the same text is kept once", () => {
  const { packages, texts } = collect(
    [
      crate("a", "MIT", { LICENSE: MIT }),
      crate("b", "MIT", { "LICENSE-MIT": MIT.replaceAll("\n", "\r\n") }),
    ],
    [],
  );
  assert.equal(texts.length, 1);
  assert.deepEqual(
    packages.map((p) => p.texts),
    [[0], [0]],
  );
});

test("texts for code copied into a package come along, but not its other folders'", () => {
  const dir = folder({
    LICENSE: "one",
    "src/spin/LICENSE": "two",
    "src/copying.rs": "code",
    "vendor/x/COPYING": "three",
  });
  assert.deepEqual(
    licenseFiles(dir).map((file) => readFileSync(file, "utf8")),
    ["one", "two"],
  );
});

test("a kept text fills in, until the package's license changes", () => {
  const kept = [{ packages: ["a"], license: "MIT", note: "Copyright: A.", texts: [MIT] }];
  const ok = collect([crate("a", "MIT", {})], kept);
  assert.deepEqual(ok.problems, []);
  assert.equal(ok.packages[0].note, "Copyright: A.");
  const changed = collect([crate("a", "ISC", {})], kept);
  assert.equal(changed.problems.length, 1);
});

test("MPL-2.0 packages say where their source is", () => {
  const { packages } = collect([crate("a", "MPL-2.0", { LICENSE: MPL })], []);
  assert.equal(packages[0].source, "https://crates.io/crates/a/1.0.0");
});

test("shipped crates leave out tests, build tools and Grace herself", () => {
  const pkg = (name, source = "registry") => ({
    id: name,
    name,
    version: "1.0.0",
    license: "MIT",
    source,
    manifest_path: `/${name}/Cargo.toml`,
  });
  const dep = (pkg, kind) => ({ pkg, dep_kinds: [{ kind }] });
  const metadata = {
    packages: [pkg("grace-app", null), pkg("used"), pkg("deeper"), pkg("tested"), pkg("built")],
    resolve: {
      nodes: [
        {
          id: "grace-app",
          deps: [dep("used", null), dep("tested", "dev"), dep("built", "build")],
        },
        { id: "used", deps: [dep("deeper", null)] },
        { id: "deeper", deps: [] },
        { id: "tested", deps: [] },
        { id: "built", deps: [] },
      ],
    },
  };
  assert.deepEqual(
    shippedCrates([metadata, metadata]).map((c) => c.name),
    ["deeper", "used"],
  );
});

test("Rust's own notices become plain text, each once", () => {
  const html = `<h1>Copyright notices</h1><p>Copyright: A &#38; B</p>
    <h2 id="out-of-tree-dependencies">Out-of-tree dependencies</h2>
    <h3>📦 x-1.0.0</h3><p><b>License:</b> MIT</p><details><pre>\nText &#34;one&#34;\n</pre></details>
    <h3>📦 y-1.0.0</h3><p><b>License:</b> MIT</p><details><pre>\nText &#34;one&#34;\n</pre></details>`;
  const [about, ...texts] = rustNotices(html);
  assert.match(about, /Copyright: A & B/);
  assert.match(about, /x-1\.0\.0\nLicense: MIT/);
  assert.doesNotMatch(about, /Text "one"/);
  assert.deepEqual(texts, ['Text "one"']);
});
