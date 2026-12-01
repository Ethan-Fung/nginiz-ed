#!/usr/bin/env node
// Checks that every workspace crate has exactly one home in the e-stack docs tree,
// and that the project overview links every subsystem document.
//
// Usage: node script/check-docs-coverage.js
// Exit codes: 0 = covered, 1 = missing/duplicate/unlinked, 2 = could not determine.

const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

const repoRoot = path.resolve(__dirname, "..");
const docsRoot = path.join(repoRoot, "e-stack-docs");
const overviewPath = path.join(docsRoot, "系统设计总览.md");
const SUBSYSTEM_SUFFIX = "-分系统设计说明书.md";

function fail(message) {
  console.error(message);
  process.exit(2);
}

if (!fs.existsSync(docsRoot)) {
  fail(`找不到文档树：${docsRoot}`);
}
if (!fs.existsSync(overviewPath)) {
  fail(`找不到总览：${overviewPath}`);
}

let metadata;
try {
  metadata = JSON.parse(
    execFileSync("cargo", ["metadata", "--no-deps", "--format-version", "1"], {
      cwd: repoRoot,
      maxBuffer: 64 * 1024 * 1024,
    }).toString("utf8"),
  );
} catch (error) {
  fail(`cargo metadata 执行失败：${error.message}`);
}

const crates = metadata.packages
  .map((pkg) => pkg.name)
  .sort((left, right) => left.localeCompare(right));

const subsystemDocs = [];
for (const entry of fs.readdirSync(docsRoot, { withFileTypes: true })) {
  if (!entry.isDirectory()) continue;
  const directory = path.join(docsRoot, entry.name);
  for (const file of fs.readdirSync(directory)) {
    if (!file.endsWith(SUBSYSTEM_SUFFIX)) continue;
    const fullPath = path.join(directory, file);
    subsystemDocs.push({
      subsystem: entry.name,
      relativePath: path.relative(repoRoot, fullPath).replaceAll("\\", "/"),
      content: fs.readFileSync(fullPath, "utf8"),
    });
  }
}

if (subsystemDocs.length === 0) {
  fail(`文档树里没有任何 ${SUBSYSTEM_SUFFIX} 文档`);
}

const overview = fs.readFileSync(overviewPath, "utf8");
const unlinkedSubsystems = subsystemDocs
  .filter((doc) => !overview.includes(doc.relativePath.split("/").slice(-1)[0]))
  .map((doc) => doc.relativePath);

// Only rows inside the "crate 清单" section count as a crate's home; a crate
// mentioned in any other table (e.g. a list of global singletons) is prose.
function crateInventorySection(content) {
  const lines = content.split("\n");
  const sectionPattern = /^##\s+\d+\.\s*crate 清单\s*$/;
  const start = lines.findIndex((line) => sectionPattern.test(line.trim()));
  if (start === -1) return "";
  let end = lines.length;
  for (let index = start + 1; index < lines.length; index += 1) {
    if (/^##\s/.test(lines[index])) {
      end = index;
      break;
    }
  }
  return lines.slice(start, end).join("\n");
}

const homes = new Map();
for (const crate of crates) {
  const rowPattern = new RegExp("^\\|\\s*`" + crate + "`\\s*\\|", "m");
  const matches = subsystemDocs
    .filter((doc) => rowPattern.test(crateInventorySection(doc.content)))
    .map((doc) => doc.subsystem);
  homes.set(crate, matches);
}

const missing = crates.filter((crate) => homes.get(crate).length === 0);
const duplicated = crates.filter((crate) => homes.get(crate).length > 1);

console.log(`文档树：${docsRoot}`);
console.log(`分系统文档：${subsystemDocs.length} 份（${subsystemDocs.map((doc) => doc.subsystem).join(", ")}）`);
console.log(`workspace 成员：${crates.length} 个`);

let problems = 0;
if (missing.length > 0) {
  problems += 1;
  console.error(`\n缺少文档落点的 crate（${missing.length} 个）：`);
  for (const crate of missing) console.error(`  - ${crate}`);
}
if (duplicated.length > 0) {
  problems += 1;
  console.error(`\n被多个分系统同时列出的 crate（${duplicated.length} 个）：`);
  for (const crate of duplicated) {
    console.error(`  - ${crate}: ${homes.get(crate).join(", ")}`);
  }
}
if (unlinkedSubsystems.length > 0) {
  problems += 1;
  console.error(`\n总览未链接的分系统文档（${unlinkedSubsystems.length} 份）：`);
  for (const doc of unlinkedSubsystems) console.error(`  - ${doc}`);
}

if (problems > 0) {
  console.error("\n结论：文档未覆盖全部成员");
  process.exit(1);
}

console.log("\n结论：全部 workspace 成员都有且只有一个文档落点，总览已链接每一份分系统文档");
