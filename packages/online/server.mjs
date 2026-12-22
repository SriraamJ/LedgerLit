import { createHash, timingSafeEqual } from "node:crypto"
import { readFile } from "node:fs/promises"
import { createServer } from "node:http"
import { extname, resolve } from "node:path"
import pg from "pg"
import { InputError, createDocument, listDemo } from "./ledger.mjs"

const database = process.env.LEDGERLIT_DEMO_DATABASE_URL
const token = process.env.LEDGERLIT_DEMO_TOKEN
if (!database || !token || token.length < 24) {
  throw new Error("Set LEDGERLIT_DEMO_DATABASE_URL and a demo access code of at least 24 characters.")
}
const port = Number(process.env.PORT ?? 1421)
const host = process.env.HOST ?? "127.0.0.1"
const frontend = resolve(process.env.LEDGERLIT_DEMO_FRONTEND ?? "dist-online")
const origins = new Set(["http://tauri.localhost", "tauri://localhost", process.env.LEDGERLIT_DEMO_PUBLIC_ORIGIN].filter(Boolean))
const digest = value => createHash("sha256").update(value).digest()
const expected = digest(`Bearer ${token}`)
const pool = new pg.Pool({ connectionString: database })
await pool.query(await readFile(new URL("demo.sql", import.meta.url), "utf8"))

const types = { ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8", ".woff2": "font/woff2", ".svg": "image/svg+xml" }

function reply(response, status, value) {
  response.writeHead(status, { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store" })
  response.end(JSON.stringify(value))
}

async function requestBody(request) {
  const chunks = []
  let length = 0
  for await (const chunk of request) {
    length += chunk.length
    if (length > 16000) throw new InputError("The document is too large.", 413)
    chunks.push(chunk)
  }
  try { return JSON.parse(Buffer.concat(chunks).toString("utf8")) }
  catch { throw new InputError("Enter a valid document.") }
}

const server = createServer(async (request, response) => {
  response.setHeader("X-Content-Type-Options", "nosniff")
  response.setHeader("Referrer-Policy", "no-referrer")
  try {
    const url = new URL(request.url, "http://localhost")
    if (request.method === "GET" && url.pathname === "/health") {
      await pool.query("SELECT 1")
      return reply(response, 200, { status: "ready", workspace: "demo" })
    }
    if (url.pathname.startsWith("/api/")) {
      const origin = request.headers.origin
      if (origin && !origins.has(origin) && origin !== `http://${request.headers.host}`) {
        return reply(response, 403, { error: "This app origin is not configured for the demo." })
      }
      if (origin) {
        response.setHeader("Access-Control-Allow-Origin", origin)
        response.setHeader("Vary", "Origin")
      }
      if (request.method === "OPTIONS") {
        response.writeHead(204, { "Access-Control-Allow-Methods": "GET, POST, OPTIONS", "Access-Control-Allow-Headers": "Authorization, Content-Type" })
        return response.end()
      }
      if (!timingSafeEqual(digest(request.headers.authorization ?? ""), expected)) {
        return reply(response, 401, { error: "Enter the demo access code." })
      }
      if (request.method === "GET" && url.pathname === "/api/demo") return reply(response, 200, await listDemo(pool))
      if (request.method === "POST" && url.pathname === "/api/documents") {
        return reply(response, 201, await createDocument(pool, await requestBody(request)))
      }
    }
    if (request.method === "GET" && (url.pathname === "/" || /^\/assets\/[a-zA-Z0-9._-]+$/.test(url.pathname))) {
      const file = url.pathname === "/" ? "index.html" : url.pathname.slice(1)
      try {
        const content = await readFile(resolve(frontend, file))
        response.writeHead(200, {
          "Content-Type": types[extname(file)] ?? "application/octet-stream",
          "Cache-Control": file === "index.html" ? "no-cache" : "public, max-age=31536000, immutable",
        })
        return response.end(content)
      } catch (error) {
        if (error.code !== "ENOENT") throw error
      }
    }
    reply(response, 404, { error: "Page not found." })
  } catch (error) {
    if (error instanceof InputError) return reply(response, error.status, { error: error.message })
    console.error("LedgerLit demo request failed:", error.code ?? error.name)
    reply(response, 500, { error: "The demo could not complete this request. Try again." })
  }
})
server.listen(port, host, () => console.log(`LedgerLit demo listening on ${host}:${port}`))
for (const signal of ["SIGINT", "SIGTERM"]) process.once(signal, () => server.close(() => void pool.end()))
