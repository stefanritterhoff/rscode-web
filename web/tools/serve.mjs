// Serves `web/app/dist` on loopback, which is what a look at the port needs: `index.html` fetches the module
// beside it, and a static server is the whole requirement.
//
//   node web/tools/serve.mjs [root] [port]
//
// No cross-origin isolation headers: `gpui_web` is built without `multithreaded` (`web/plan.md` S1), so the page
// wants no shared memory, and COEP only gets in the way of anything a probe loads beside it. `no-store` because the
// point of serving a build is that the next one is visible.
import fs from "node:fs";
import http from "node:http";
import path from "node:path";

const root = path.resolve(process.argv[2] ?? new URL("../app/dist", import.meta.url).pathname);
const port = Number(process.argv[3] ?? 8080);
const types = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".mjs": "text/javascript",
  ".wasm": "application/wasm",
  ".css": "text/css",
  ".json": "application/json",
  ".ttf": "font/ttf",
  ".woff": "font/woff",
  ".woff2": "font/woff2",
};

http
  .createServer((request, response) => {
    const url = decodeURIComponent((request.url ?? "/").split("?")[0]);
    let file = path.join(root, url === "/" ? "index.html" : url);
    if (!fs.existsSync(file) || fs.statSync(file).isDirectory()) {
      file = path.join(root, "index.html");
    }
    response.setHeader("Cache-Control", "no-store");
    response.setHeader("Content-Type", types[path.extname(file)] ?? "application/octet-stream");
    fs.createReadStream(file).pipe(response);
  })
  .listen(port, "127.0.0.1", () => console.log(`serving ${root} on port ${port}`));
