// Other people's licenses: writes ui/public/licenses.json, the name, version,
// license and full license text of everything Grace's installers carry. The
// About Grace page shows it.
//
//   node scripts/licenses.mjs
//
// Fails when a part has no text for its license, so the app can't be built
// without one, and CI says so on every change. When it does, find the text in
// the package's own project and add it to assets/licenses/kept.json.
import { exec, execFile } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { pathToFileURL } from "node:url";
import { promisify } from "node:util";

const root = join(import.meta.dirname, "..");
const keptDir = join(root, "assets", "licenses");
const output = join(root, "ui", "public", "licenses.json");
const run = promisify(execFile);
const shell = promisify(exec); // pnpm is a script on Windows, so it needs one

/** What release.yml builds: Windows, both halves of the Mac app, and Linux. */
const TARGETS = [
  "x86_64-pc-windows-msvc",
  "aarch64-apple-darwin",
  "x86_64-apple-darwin",
  "x86_64-unknown-linux-gnu",
];

/** Words that only the full text of each license has. */
const TELLTALE = {
  "0BSD": "permission to use, copy, modify, and/or distribute this software",
  "Apache-2.0": "terms and conditions for use, reproduction, and distribution",
  "Apache-2.0 WITH LLVM-exception": "llvm exceptions to the apache 2.0 license",
  "BSD-2-Clause": "redistribution and use in source and binary forms",
  "BSD-3-Clause": "endorse or promote products derived from this software",
  "BSL-1.0": "boost software license - version 1.0",
  "CC0-1.0": "cc0 1.0 universal",
  "CDLA-Permissive-2.0": "community data license agreement - permissive - version 2.0",
  ISC: "permission to use, copy, modify, and/or distribute this software",
  MIT: "permission is hereby granted, free of charge",
  "MIT-0": "permission is hereby granted, free of charge",
  "MPL-2.0": "each contributor hereby grants you a world-wide, royalty-free",
  "OFL-1.1": "sil open font license version 1.1",
  "Unicode-3.0": "unicode license v3",
  Unlicense: "this is free and unencumbered software released into the public domain",
  Zlib: "this software is provided 'as-is', without any express or implied warranty",
};

/** The fonts, by the names people know. */
const FONTS = {
  "@fontsource-variable/inter": "Inter",
  "@fontsource-variable/jetbrains-mono": "JetBrains Mono",
  "@fontsource-variable/space-grotesk": "Space Grotesk",
};

const oneLine = (text) => text.replace(/\s+/g, " ").trim();
const tidy = (text) =>
  text
    .replace(/^\uFEFF/, "")
    .replace(/\r\n?/g, "\n")
    .trim();

/** Whether `texts` hold what the license expression asks for: any side of an OR, each of an AND. */
export function covered(expression, texts) {
  if (!expression) return false;
  const all = texts.map((text) => oneLine(text).toLowerCase());
  const tokens = expression
    .replace(/\//g, " OR ")
    .replace(/\s+WITH\s+/g, "+WITH+")
    .match(/[()]|[^\s()]+/g);
  let at = 0;
  const single = () => {
    const token = tokens[at++];
    if (token === "(") {
      const inside = either();
      at++; // ")"
      return inside;
    }
    const words = TELLTALE[token?.replaceAll("+WITH+", " WITH ")];
    return words !== undefined && all.some((text) => text.includes(words));
  };
  // Each side is read even when the answer is known, to move past its words.
  const both = () => {
    let ok = single();
    while (tokens[at] === "AND") {
      at++;
      ok = single() && ok;
    }
    return ok;
  };
  const either = () => {
    let ok = both();
    while (tokens[at] === "OR") {
      at++;
      ok = both() || ok;
    }
    return ok;
  };
  return either() && at === tokens.length;
}

const NAMED = /^(licen[sc]e|copying|copyright|notice|unlicense|patents|ofl)/i;

/**
 * The license files of a package, and of code copied into its `src`. Other
 * folders hold tests, or libraries Grace doesn't build in (D-Bus, SQLCipher).
 */
export function licenseFiles(dir) {
  const found = [];
  const look = (folder, all) => {
    for (const entry of readdirSync(folder, { withFileTypes: true })) {
      const path = join(folder, entry.name);
      if (entry.isDirectory()) {
        if (all || entry.name === "src") look(path, true);
      } else if (NAMED.test(entry.name) && !/\.(rs|toml|[cm]?[jt]sx?|json)$/.test(entry.name)) {
        found.push(path);
      }
    }
  };
  look(dir, false);
  return found.sort();
}

/** Every crate that `cargo metadata` says Grace's app or CLI uses to run, each once. */
export function shippedCrates(metadatas) {
  const crates = new Map();
  for (const { packages, resolve } of metadatas) {
    const nodes = new Map(resolve.nodes.map((node) => [node.id, node]));
    const byId = new Map(packages.map((p) => [p.id, p]));
    const seen = new Set();
    const visit = (id) => {
      if (seen.has(id)) return;
      seen.add(id);
      const { source, name, version, license, manifest_path } = byId.get(id);
      if (source) {
        crates.set(`${name} ${version}`, {
          kind: "engine",
          name,
          version,
          license,
          dir: dirname(manifest_path),
        });
      }
      for (const dep of nodes.get(id).deps) {
        if (dep.dep_kinds.some(({ kind }) => kind === null)) visit(dep.pkg);
      }
    };
    for (const p of packages) {
      if (!p.source && ["grace-app", "grace-cli"].includes(p.name)) visit(p.id);
    }
  }
  return [...crates.values()].sort(byName);
}

const byName = (a, b) =>
  a.name < b.name ? -1 : a.name > b.name ? 1 : a.version < b.version ? -1 : 1;

/**
 * Gives each part its texts, keeping equal texts once. A part has `dir`, where
 * its files are, or `texts` of its own. `problems` names the parts whose
 * license text is missing.
 */
export function collect(parts, kept) {
  const texts = [];
  const index = new Map();
  const problems = [];
  const keep = (text) => {
    const key = oneLine(text);
    if (!index.has(key)) {
      index.set(key, texts.length);
      texts.push(tidy(text));
    }
    return index.get(key);
  };
  const packages = parts.map((part) => {
    const { kind, name, version, license } = part;
    let own = part.texts ?? licenseFiles(part.dir).map((file) => readFileSync(file, "utf8"));
    let note = part.note;
    if (!part.texts && !covered(license, own)) {
      const spare = kept.find((k) => k.packages.includes(name) && k.license === license);
      if (spare && covered(license, spare.texts)) {
        own = [...own, ...spare.texts];
        note = spare.note;
      } else {
        problems.push(
          `${name} ${version} has no text for its license (${license ?? "none named"})`,
        );
      }
    }
    return {
      kind,
      name,
      version,
      license,
      ...(note && { note }),
      // MPL-2.0 asks us to say where the source is. Grace changes none of it.
      ...(license?.includes("MPL-2.0") && {
        source: `https://crates.io/crates/${name}/${version}`,
      }),
      texts: [...new Set(own.map(keep))],
    };
  });
  return { packages, texts, problems };
}

const plain = (html) =>
  html
    .replace(/<(?!\/?[a-z])/gi, "&lt;")
    .replace(/<[^>]*>/g, "")
    .replace(/&#(\d+);/g, (_, code) => String.fromCodePoint(Number(code)))
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&");

/** Rust's COPYRIGHT-library.html as text: what it says about each part, then each notice once. */
export function rustNotices(html) {
  const body = html.replace(/<!DOCTYPE[^>]*>|<(head|style)\b[\s\S]*?<\/\1>/gi, "");
  const notices = [...body.matchAll(/<pre>([\s\S]*?)<\/pre>/g)].map((m) => tidy(plain(m[1])));
  const about = plain(
    body.replace(/<details>[\s\S]*?<\/details>/g, "").replace(/<\/(p|h\d|li)>/g, "\n"),
  )
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line && line !== "Notices:")
    .join("\n");
  return [about, ...new Set(notices)];
}

async function crates() {
  const metadatas = await Promise.all(
    TARGETS.map(async (target) => {
      const args = ["metadata", "--format-version", "1", "--locked", "--filter-platform", target];
      const { stdout } = await run("cargo", args, { cwd: root, maxBuffer: 1 << 28 });
      return JSON.parse(stdout);
    }),
  );
  return shippedCrates(metadatas);
}

async function npmPackages() {
  const { stdout: list } = await shell("pnpm -C ui licenses list --prod --json", { cwd: root });
  const packages = Object.values(JSON.parse(list))
    .flat()
    .flatMap(({ name, license, versions, paths }) =>
      versions.map((version, i) => ({
        kind: name.startsWith("@fontsource") ? "fonts" : "window",
        name: FONTS[name] ?? name,
        version,
        license,
        dir: paths[i],
      })),
    );
  // A build tool, but its base styles end up in the page.
  const tailwind = join(root, "ui", "node_modules", "tailwindcss");
  const { name, version, license } = JSON.parse(
    readFileSync(join(tailwind, "package.json"), "utf8"),
  );
  packages.push({ kind: "window", name, version, license, dir: tailwind });
  return packages.sort(byName);
}

/** What's inside the programs without being a package of its own. */
async function hiddenParts(shipped) {
  const { stdout: sysroot } = await run("rustc", ["--print", "sysroot"], { cwd: root });
  const { stdout: rustc } = await run("rustc", ["--version"], { cwd: root });
  const docs = join(sysroot.trim(), "share", "doc", "rust");
  const license = (name) => readFileSync(join(docs, "licenses", `${name}.txt`), "utf8");

  const sqlite = shipped.find((c) => c.name === "libsqlite3-sys");
  const header = readFileSync(join(sqlite.dir, "sqlite3", "sqlite3.h"), "utf8");

  // The crate's changelog names the version of Microsoft's SDK. Look there, and
  // at that version's license on nuget.org, before changing these two.
  const loader = shipped.find((c) => c.name === "webview2-com-sys");
  if (loader.version !== "0.38.2") {
    throw new Error(
      "webview2-com-sys changed: check which WebView2 loader it carries (hiddenParts)",
    );
  }
  return [
    {
      name: "Rust's standard library",
      version: rustc.split(" ")[1],
      license: "MIT OR Apache-2.0",
      texts: [
        ...rustNotices(readFileSync(join(docs, "COPYRIGHT-library.html"), "utf8")),
        ...["Apache-2.0", "LLVM-exception", "MIT", "Unicode-3.0"].map(license),
      ],
    },
    {
      name: "SQLite",
      version: header.match(/#define SQLITE_VERSION\s+"([^"]+)"/)[1],
      license: "Public domain",
      texts: [
        header.match(/The author disclaims[\s\S]*?than you give\./)[0].replace(/^\*\* ?/gm, ""),
      ],
    },
    {
      name: "Microsoft WebView2 loader",
      version: "1.0.3650.58",
      license: "BSD-3-Clause",
      texts: [readFileSync(join(keptDir, "webview2-loader.txt"), "utf8")],
    },
  ].map((part) => ({ kind: "inside", ...part }));
}

async function main() {
  const kept = JSON.parse(readFileSync(join(keptDir, "kept.json"), "utf8")).map((entry) => ({
    ...entry,
    texts: entry.files.map((file) => readFileSync(join(keptDir, file), "utf8")),
  }));
  const [npm, shipped] = await Promise.all([npmPackages(), crates()]);
  const parts = [...npm, ...shipped, ...(await hiddenParts(shipped))];
  const { packages, texts, problems } = collect(parts, kept);
  if (problems.length > 0) {
    console.error(`${problems.join("\n")}\nAdd each text to assets/licenses/kept.json.`);
    process.exit(1);
  }
  mkdirSync(dirname(output), { recursive: true });
  writeFileSync(output, JSON.stringify({ packages, texts }));
  console.log(`${packages.length} parts, ${texts.length} license texts: ${relative(root, output)}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) await main();
