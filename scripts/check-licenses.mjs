// R16: everything Grace ships must be free, under permissive open-source licenses.
// Checks the production dependencies of the UI and the browser extension (dev
// tools aren't shipped).
import { execSync } from "node:child_process";

const ALLOWED = new Set([
  "MIT",
  "MIT-0",
  "Apache-2.0",
  "BSD-2-Clause",
  "BSD-3-Clause",
  "ISC",
  "0BSD",
  "CC0-1.0",
  "Zlib",
  "OFL-1.1",
  "BlueOak-1.0.0",
  "Unicode-3.0",
  "Unlicense",
  "MPL-2.0",
]);

function allowed(expression) {
  const clean = expression.replace(/[()]/g, " ").trim();
  if (clean.includes(" OR ")) return clean.split(" OR ").some((part) => allowed(part));
  if (clean.includes(" AND ")) return clean.split(" AND ").every((part) => allowed(part));
  return ALLOWED.has(clean);
}

let bad = 0;
for (const part of ["ui", "extension"]) {
  const output = execSync(`pnpm -C ${part} licenses list --prod --json`, { encoding: "utf8" });
  for (const [license, packages] of Object.entries(JSON.parse(output))) {
    const names = packages.map((p) => `${p.name}@${p.versions?.join(",") ?? p.version ?? ""}`);
    if (allowed(license)) {
      console.log(`ok   ${part}, ${license}: ${names.length} package(s)`);
    } else {
      bad += names.length;
      console.log(`DENY ${part}, ${license}: ${names.join(", ")}`);
    }
  }
}
process.exit(bad ? 1 : 0);
