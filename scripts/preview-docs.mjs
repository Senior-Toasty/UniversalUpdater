import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HOST = "0.0.0.0";
const PORT = Number(process.env.PORT) || 3000;

const ROOT_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const DOC_ROOT = path.join(ROOT_DIR, "target", "doc");
const ENTRY_FILE = path.join(DOC_ROOT, "universal_updater_core", "index.html");

const MIME_TYPES = {
  ".css": "text/css; charset=utf-8",
  ".html": "text/html; charset=utf-8",
  ".ico": "image/x-icon",
  ".js": "application/javascript; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".mjs": "application/javascript; charset=utf-8",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".txt": "text/plain; charset=utf-8",
  ".woff": "font/woff",
  ".woff2": "font/woff2",
};

if (process.argv.includes("--check")) {
  if (fs.existsSync(ENTRY_FILE)) {
    console.log("Rustdoc preview ready:", ENTRY_FILE);
  } else {
    console.log("Note: target/doc/universal_updater_core/index.html not built yet; fallback page enabled.");
  }
  process.exit(0);
}

function escapeHtml(text) {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;");
}

function sendFallback(res) {
  const readmePath = path.join(ROOT_DIR, "README.md");
  const readme = fs.existsSync(readmePath)
    ? fs.readFileSync(readmePath, "utf8")
    : "UniversalUpdater Rust SDK (run `cargo doc --workspace --no-deps` to build API docs).";
  const body = `<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>UniversalUpdater Rust SDK</title></head>
<body style="font-family:system-ui,sans-serif;max-width:760px;margin:2rem auto;padding:0 1rem;line-height:1.5">
<h1>UniversalUpdater Rust SDK</h1>
<p>Rustdoc output was not found at <code>target/doc/universal_updater_core/index.html</code>.</p>
<p>Run <code>cargo doc --workspace --no-deps</code> to generate browsable API documentation.</p>
<pre style="white-space:pre-wrap;background:#f5f5f5;padding:1rem;border-radius:6px">${escapeHtml(readme)}</pre>
</body>
</html>`;
  res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
  res.end(body);
}

const server = http.createServer((req, res) => {
  if (req.method !== "GET" && req.method !== "HEAD") {
    res.writeHead(405, { "Content-Type": "text/plain; charset=utf-8" });
    res.end("Method Not Allowed");
    return;
  }

  let pathname = "/";
  try {
    pathname = decodeURIComponent(new URL(req.url ?? "/", `http://${HOST}:${PORT}`).pathname);
  } catch {
    res.writeHead(400, { "Content-Type": "text/plain; charset=utf-8" });
    res.end("Bad Request");
    return;
  }

  if (pathname === "/healthz") {
    res.writeHead(200, { "Content-Type": "text/plain; charset=utf-8" });
    res.end("ok");
    return;
  }

  if (pathname === "/" || pathname === "/index.html") {
    if (fs.existsSync(ENTRY_FILE)) {
      res.writeHead(302, { Location: "/universal_updater_core/index.html" });
      res.end();
      return;
    }
    sendFallback(res);
    return;
  }

  const relative = pathname.replace(/^\/+/, "");
  const resolved = path.resolve(DOC_ROOT, relative);
  if (resolved !== DOC_ROOT && !resolved.startsWith(DOC_ROOT + path.sep)) {
    res.writeHead(403, { "Content-Type": "text/plain; charset=utf-8" });
    res.end("Forbidden");
    return;
  }

  let target = resolved;
  if (fs.existsSync(target) && fs.statSync(target).isDirectory()) {
    target = path.join(target, "index.html");
  }

  if (!fs.existsSync(target) || !fs.statSync(target).isFile()) {
    res.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" });
    res.end("Not Found");
    return;
  }

  const ext = path.extname(target).toLowerCase();
  const contentType = MIME_TYPES[ext] ?? "application/octet-stream";
  res.writeHead(200, { "Content-Type": contentType });
  if (req.method === "HEAD") {
    res.end();
    return;
  }
  fs.createReadStream(target).pipe(res);
});

server.listen(PORT, HOST, () => {
  console.log(`UniversalUpdater Rustdoc server listening on http://${HOST}:${PORT}`);
});
