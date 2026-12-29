// Serves the pages that the browser scenes open, so that they need no internet.
//
//   node packages/app/gpui/parity/page-server.mjs
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";

// Fixed, because the address is in the captures.
export const PAGES_URL = "http://localhost:18790";

const folder = fileURLToPath(new URL("./pages/", import.meta.url));
const TYPES = { ".html": "text/html", ".png": "image/png", ".csv": "text/csv" };

let started = null;

/** Starts the server once. It does not keep the process alive. */
export function servePages() {
  started ??= new Promise((resolve, reject) => {
    const server = createServer(async (request, response) => {
      const { pathname } = new URL(request.url, PAGES_URL);
      const file = path.join(folder, path.basename(pathname));
      try {
        const content = await readFile(file);
        response.writeHead(200, {
          "Content-Type": `${TYPES[path.extname(file)]}; charset=utf-8`,
          "Cache-Control": "no-store",
        });
        response.end(content);
      } catch {
        response.writeHead(404).end();
      }
    });
    server.once("error", reject);
    server.listen(Number(new URL(PAGES_URL).port), "127.0.0.1", () => resolve(server));
    server.unref();
  });
  return started;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  (await servePages()).ref();
  console.log(PAGES_URL);
}
