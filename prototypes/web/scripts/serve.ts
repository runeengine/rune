// Serves target/www, or another directory, on localhost, where browsers allow OPFS without HTTPS:
// npm run serve -- [port] [directory]
// As a site would, it sends a file compressed if there is a `.br` of it (`bundle --dist`).
import { createServer, type Server } from "node:http";
import { readFile } from "node:fs/promises";
import type { AddressInfo } from "node:net";
import { extname, join, normalize, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const www = fileURLToPath(new URL("../target/www", import.meta.url));
const types: Record<string, string> = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };

export function serve(port: number, root = www): Promise<Server> {
  const server = createServer(async (request, response) => {
    let path = decodeURIComponent(new URL(request.url!, "http://localhost").pathname);
    if (path.endsWith("/")) path += "index.html";
    try {
      // Normalized from the root, so that no `..` leads out of it.
      const file = join(root, normalize(path));
      const brotli = /\bbr\b/.test(String(request.headers["accept-encoding"]));
      const compressed = brotli && (await readFile(`${file}.br`).catch(() => undefined));
      const data = compressed || (await readFile(file));
      if (compressed) response.setHeader("content-encoding", "br");
      // The directories in `pkg` are named by their contents; the rest is asked for every time.
      const kept = /^\/pkg\/[^/]+\//.test(path);
      response.setHeader("cache-control", kept ? "public, max-age=31536000, immutable" : "no-cache");
      response.setHeader("vary", "accept-encoding");
      response.setHeader("content-type", types[extname(path)] ?? "application/octet-stream");
      response.end(data);
    } catch {
      response.writeHead(404).end();
    }
  });
  return new Promise((done) => server.listen(port, "127.0.0.1", () => done(server)));
}

/** The port of a server that `serve` started. */
export function portOf(server: Server): number {
  return (server.address() as AddressInfo).port;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [port = 8080, root] = process.argv.slice(2);
  const server = await serve(Number(port), root && resolve(root));
  console.log(`http://localhost:${portOf(server)}/${root ? "" : "?rpak=hello_web.rpak"}`);
}
