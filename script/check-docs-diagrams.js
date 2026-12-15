#!/usr/bin/env node
// Checks the diagram side of the e-stack docs tree:
//   1. every .puml has a rendered .svg next to it, and vice versa;
//   2. every .svg is referenced from a Markdown file in the same directory;
//   3. every subsystem / feature document references at least one diagram,
//      unless it opts out with this standalone HTML comment (outside code fences):
//        <!-- check-docs-diagrams: exempt-no-diagram; reason=<non-empty reason> -->
//      The exemption is only for approved no-diagram documents (for example a
//      fixed linear mapping). It must carry a reason, is reported in the output,
//      only waives rule 3 (pair/reference checks still run), and conflicts with
//      a document that also references a diagram.
//
// Usage:
//   node script/check-docs-diagrams.js            # verify only (no Java needed)
//   PLANTUML_JAR=<path> node script/check-docs-diagrams.js --render
//                                                 # check syntax and render all .puml first
// Exit codes: 0 = clean, 1 = violations, 2 = cannot determine.

const { execFileSync, spawnSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

const repoRoot = path.resolve(__dirname, "..");
const docsRoot = path.join(repoRoot, "e-stack-docs");
const render = process.argv.includes("--render");
const javaToolFailurePattern =
  /Unable to access jarfile|Invalid or corrupt jarfile|Could not find or load main class|UnsupportedClassVersionError|Could not create the Java Virtual Machine|Error occurred during initialization of VM|OutOfMemoryError|Exception in thread "main"/i;

if (!fs.existsSync(docsRoot)) {
  console.error(`找不到文档树：${docsRoot}`);
  process.exit(2);
}

function walk(directory, out = []) {
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) walk(full, out);
    else out.push(full);
  }
  return out;
}

const files = walk(docsRoot);
const pumlFiles = files.filter((file) => file.endsWith(".puml"));
const svgFiles = files.filter((file) => file.endsWith(".svg"));
const markdownFiles = files.filter((file) => file.endsWith(".md"));

const problems = [];

if (render) {
  const jar = process.env.PLANTUML_JAR;
  if (!jar || !fs.existsSync(jar)) {
    console.error("--render 需要 PLANTUML_JAR 指向已下载的 plantuml.jar");
    process.exit(2);
  }
  const java = process.env.JAVA_BIN || "java";
  for (const puml of pumlFiles) {
    const check = spawnSync(java, ["-jar", jar, "--check-syntax", "--stop-on-error", puml], {
      encoding: "utf8",
    });
    if (check.error || check.signal || check.status === null) {
      const diagnostic = [check.error?.message, check.signal ? `signal=${check.signal}` : null]
        .filter(Boolean)
        .join("; ");
      const output = [check.stderr, check.stdout]
        .filter((part) => typeof part === "string" && part.trim())
        .join("\n");
      console.error(
        `无法判定：无法执行 PlantUML 语法校验（java=${java}，${diagnostic || "没有退出状态"}）：${path.relative(repoRoot, puml)}` +
          (output ? `\n${output}` : ""),
      );
      process.exit(2);
    }
    if (check.status !== 0) {
      const output = [check.stderr, check.stdout]
        .filter((part) => typeof part === "string" && part.trim())
        .join("\n");
      if (check.status !== 1 || javaToolFailurePattern.test(output)) {
        console.error(
          `无法判定：PlantUML 语法校验异常退出（exit ${check.status}）：${path.relative(repoRoot, puml)}` +
            (output ? `\n${output}` : ""),
        );
        process.exit(2);
      }
      problems.push(`语法校验失败（exit ${check.status}）：${path.relative(repoRoot, puml)}` + (output ? `\n${output}` : ""));
      continue;
    }
    try {
      execFileSync(java, ["-jar", jar, "-tsvg", "--no-error-image", puml, "-o", path.dirname(puml)], {
        stdio: "pipe",
      });
    } catch (error) {
      const stderr = typeof error.stderr === "string" ? error.stderr.trim() : "";
      const stdout = typeof error.stdout === "string" ? error.stdout.trim() : "";
      const detail = [stderr, stdout].filter(Boolean).join("\n");
      const exit = error.status === undefined || error.status === null ? "null" : error.status;
      const reason = error.signal ? `signal=${error.signal}` : error.message;
      console.error(
        `无法判定：PlantUML 渲染异常（exit ${exit}，${reason}）：${path.relative(repoRoot, puml)}` +
          (detail ? `\n${detail}` : ""),
      );
      process.exit(2);
    }
  }
}

const svgSet = new Set(svgFiles.map((file) => path.resolve(file)));
for (const puml of pumlFiles) {
  const svg = puml.replace(/\.puml$/, ".svg");
  if (!svgSet.has(path.resolve(svg))) {
    problems.push(`缺少成品图：${path.relative(repoRoot, puml)} 没有同名 .svg（先 --render）`);
  }
}
for (const svg of svgFiles) {
  const puml = svg.replace(/\.svg$/, ".puml");
  if (!pumlFiles.includes(puml)) {
    problems.push(`孤立成品图：${path.relative(repoRoot, svg)} 没有同名 .puml`);
  }
}

const referenced = new Set();
for (const markdown of markdownFiles) {
  const content = fs.readFileSync(markdown, "utf8");
  const directory = path.dirname(markdown);
  for (const match of content.matchAll(/!\[[^\]]*\]\(([^)]+\.svg)\)/g)) {
    const target = path.resolve(directory, match[1]);
    referenced.add(target);
    if (!svgSet.has(target)) {
      problems.push(`引用不存在的图：${path.relative(repoRoot, markdown)} -> ${match[1]}`);
    }
  }
}
for (const svg of svgFiles) {
  if (!referenced.has(path.resolve(svg))) {
    problems.push(`图未被正文引用：${path.relative(repoRoot, svg)}`);
  }
}

const documentPattern = /-(分系统设计说明书|功能设计说明书)\.md$/;
const documents = markdownFiles.filter((file) => documentPattern.test(file));

const EXEMPTION_PATTERN =
  /^<!--\s*check-docs-diagrams:\s*exempt-no-diagram\s*;\s*reason=(.+?)\s*-->$/;

function linesOutsideFences(content) {
  const lines = [];
  let fence = null;
  for (const line of content.split(/\r?\n/)) {
    const marker = line.match(/^\s{0,3}(`{3,}|~{3,})/)?.[1];
    if (marker !== undefined) {
      if (fence === null) {
        fence = marker;
        continue;
      }
      if (marker[0] === fence[0] && marker.length >= fence.length) {
        fence = null;
        continue;
      }
    }
    if (fence === null) lines.push(line);
  }
  return lines;
}

function noDiagramExemption(content) {
  let reason = null;
  let malformed = false;
  for (const line of linesOutsideFences(content)) {
    const trimmed = line.trim();
    if (!trimmed.startsWith("<!--")) continue;
    if (!/check-docs-diagrams:\s*exempt-no-diagram\b/.test(trimmed)) continue;
    const match = trimmed.match(EXEMPTION_PATTERN);
    const parsedReason = match?.[1].trim();
    if (!parsedReason) {
      malformed = true;
      continue;
    }
    reason = parsedReason;
  }
  return { reason, malformed };
}

const withoutDiagram = [];
const exemptDocuments = [];
for (const document of documents) {
  const content = fs.readFileSync(document, "utf8");
  const hasDiagram = /!\[[^\]]*\]\([^)]+\.svg\)/.test(content);
  const { reason, malformed } = noDiagramExemption(content);
  if (malformed) {
    problems.push(
      `无需配图豁免格式无效（需为独立 HTML 注释并带非空 reason）：${path.relative(repoRoot, document)}`,
    );
  }
  if (!hasDiagram) {
    if (reason === null) withoutDiagram.push(document);
    else exemptDocuments.push({ document, reason });
  } else if (reason !== null) {
    problems.push(`声明无需配图豁免但仍引用图：${path.relative(repoRoot, document)}`);
  }
}

console.log(`文档树：${docsRoot}`);
console.log(`图源：${pumlFiles.length} 份 .puml，成品：${svgFiles.length} 份 .svg，文档：${documents.length} 份`);
if (exemptDocuments.length > 0) {
  console.log(`显式豁免配图的文档（${exemptDocuments.length} 份）：`);
  for (const { document, reason } of exemptDocuments) {
    console.log(`  - ${path.relative(repoRoot, document)}：${reason}`);
  }
}

if (withoutDiagram.length > 0) {
  console.error(`\n以下文档没有任何图（${withoutDiagram.length} 份）：`);
  for (const document of withoutDiagram) console.error(`  - ${path.relative(repoRoot, document)}`);
}
if (problems.length > 0) {
  console.error(`\n问题（${problems.length} 条）：`);
  for (const problem of problems) console.error(`  - ${problem}`);
}

if (problems.length > 0 || withoutDiagram.length > 0) {
  console.error("\n结论：配图不完整");
  process.exit(1);
}

const conclusion =
  exemptDocuments.length > 0
    ? "每张图都有源与成品、都被正文引用；除显式豁免外每份文档至少一张图"
    : "每张图都有源与成品、都被正文引用，每份文档至少一张图";
console.log(`\n结论：${conclusion}`);
