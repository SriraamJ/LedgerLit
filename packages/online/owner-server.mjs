import { randomBytes } from "node:crypto"
import { spawn } from "node:child_process"
import { readFile } from "node:fs/promises"
import { createServer } from "node:http"
import { extname, resolve } from "node:path"
import { createInterface } from "node:readline"

const { LEDGERLIT_OWNER_ENGINE: engine, LEDGERLIT_OWNER_DATABASE: database,
  LEDGERLIT_OWNER_ORIGIN: configuredOrigin, LEDGERLIT_OWNER_FRONTEND: frontend } = process.env
if (!engine || !database || !configuredOrigin || !frontend) throw new Error("Configure the engine, staged database, HTTPS origin, and web build.")
const origin = new URL(configuredOrigin)
if (origin.origin !== configuredOrigin || (origin.protocol !== "https:" && origin.hostname !== "127.0.0.1")) {
  throw new Error("Use an HTTPS origin or the loopback test origin.")
}
const origins = new Set([configuredOrigin, "http://tauri.localhost", "tauri://localhost"])
const directory = resolve(frontend)
const bind = process.env.LEDGERLIT_OWNER_BIND ?? "127.0.0.1"
if (!["127.0.0.1", "0.0.0.0"].includes(bind)) throw new Error("Use the loopback or container bind address.")
const uuid = /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i
const assets = { ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8", ".woff2": "font/woff2", ".svg": "image/svg+xml" }

class RequestError extends Error {
  constructor(status, message) { super(message); this.status = status }
}

const worker = spawn(resolve(engine), [resolve(database)], { stdio: ["pipe", "pipe", "ignore"], windowsHide: true })
const pending = new Map()
let sequence = 0
let ready = false
const failWorker = () => {
  ready = false
  for (const complete of pending.values()) complete({ status: 503, error: "The company database is unavailable." })
}
worker.on("error", failWorker)
worker.on("exit", failWorker)
worker.stdin.on("error", failWorker)
createInterface({ input: worker.stdout }).on("line", line => {
  try {
    const message = JSON.parse(line)
    if (message.ready) ready = true
    else pending.get(message.id)?.(message)
  } catch { worker.kill(); failWorker() }
})

async function rpc(request) {
  if (!ready || pending.size >= 24) throw new RequestError(503, "The company database is busy or unavailable.")
  return new Promise((resolve, reject) => {
    const id = ++sequence
    const timer = setTimeout(() => {
      pending.delete(id)
      reject(new RequestError(504, "The request timed out. Try again."))
    }, 15000)
    pending.set(id, response => {
      clearTimeout(timer)
      pending.delete(id)
      if (response.error) reject(new RequestError(response.status, response.error))
      else resolve(response.result)
    })
    worker.stdin.write(JSON.stringify({ id, request }) + "\n")
  })
}

function send(response, status, value) {
  response.writeHead(status, { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store" })
  response.end(JSON.stringify(value))
}

async function body(request) {
  if (request.headers["content-type"] !== "application/json") throw new RequestError(415, "Send a JSON request.")
  const chunks = []
  let length = 0
  for await (const chunk of request) {
    length += chunk.length
    if (length > 16000) throw new RequestError(413, "The request is too large.")
    chunks.push(chunk)
  }
  try { return JSON.parse(Buffer.concat(chunks).toString("utf8")) }
  catch { throw new RequestError(400, "Enter a valid request.") }
}

const sessions = new Map()
const sessionLifetime = 8 * 60 * 60 * 1000
let signInPending = false
let failures = 0
let pausedUntil = 0
async function signIn(request) {
  if (signInPending || Date.now() < pausedUntil) throw new RequestError(429, "Try signing in again in 30 seconds.")
  const input = await body(request)
  if (signInPending || Date.now() < pausedUntil) throw new RequestError(429, "Try signing in again in 30 seconds.")
  if (typeof input?.password !== "string") throw new RequestError(400, "Enter the owner password.")
  signInPending = true
  try {
    await rpc({ action: "sign_in", password: input.password })
    failures = 0
    const now = Date.now()
    for (const [token, expiry] of sessions) if (expiry <= now) sessions.delete(token)
    if (sessions.size >= 8) sessions.delete(sessions.keys().next().value)
    const token = randomBytes(32).toString("base64url")
    sessions.set(token, now + sessionLifetime)
    return { token }
  } catch (error) {
    if (error.status === 401 && ++failures >= 5) { pausedUntil = Date.now() + 30000; failures = 0 }
    throw error
  } finally { signInPending = false }
}

const server = createServer({ requestTimeout: 20000, headersTimeout: 10000 }, async (request, response) => {
  response.setHeader("X-Content-Type-Options", "nosniff")
  response.setHeader("Referrer-Policy", "no-referrer")
  response.setHeader("Content-Security-Policy", "default-src 'self'; connect-src 'self'; img-src 'self' data:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'")
  try {
    if (!request.url?.startsWith("/") || request.url.startsWith("//")) throw new RequestError(400, "Invalid request path.")
    const url = new URL(request.url, configuredOrigin)
    const { method } = request
    if (method === "GET" && url.pathname === "/health") return send(response, ready ? 200 : 503, {
      status: ready ? "ready" : "unavailable", workspace: process.env.LEDGERLIT_OWNER_PILOT === "1" ? "owner-pilot" : "private-owner",
    })
    if (url.pathname.startsWith("/api/")) {
      const requestOrigin = request.headers.origin
      if (requestOrigin && !origins.has(requestOrigin)) throw new RequestError(403, "This app origin is unavailable.")
      if (requestOrigin) {
        response.setHeader("Access-Control-Allow-Origin", requestOrigin)
        response.setHeader("Vary", "Origin")
      }
      if (method === "OPTIONS") {
        response.writeHead(204, { "Access-Control-Allow-Methods": "GET, POST, OPTIONS", "Access-Control-Allow-Headers": "Authorization, Content-Type" })
        return response.end()
      }
      if (method === "POST" && url.pathname === "/api/owner/session") return send(response, 200, await signIn(request))
      const token = request.headers.authorization?.match(/^Bearer ([A-Za-z0-9_-]{43})$/)?.[1]
      if (!token || !(sessions.get(token) > Date.now())) throw new RequestError(401, "Sign in as the company owner.")
      if (method === "POST" && url.pathname === "/api/owner/sign-out") {
        sessions.delete(token)
        return send(response, 200, { signedOut: true })
      }
      if (method === "GET" && url.pathname === "/api/owner/workspace") return send(response, 200, await rpc({ action: "workspace" }))
      if (method === "GET" && url.pathname === "/api/owner/document") {
        const id = url.searchParams.get("id")
        const kind = url.searchParams.get("kind")
        if (!uuid.test(id ?? "") || !["invoice", "quotation"].includes(kind)) throw new RequestError(400, "Choose a valid document.")
        return send(response, 200, await rpc({ action: "document", id, quotation: kind === "quotation" }))
      }
      if (method === "POST" && url.pathname === "/api/owner/documents") return send(response, 201, await rpc({ action: "create", document: await body(request) }))
      if (method === "POST" && url.pathname === "/api/owner/quotation-status") {
        const { id, revision, status } = (await body(request)) ?? {}
        return send(response, 200, await rpc({ action: "quotation_status", id, revision, status }))
      }
    }
    if (method === "GET" && (url.pathname === "/" || /^\/assets\/[a-zA-Z0-9._-]+$/.test(url.pathname))) {
      const file = url.pathname === "/" ? "index.html" : url.pathname.slice(1)
      if (assets[extname(file)]) {
        try {
          const contents = await readFile(resolve(directory, file))
          response.writeHead(200, { "Content-Type": assets[extname(file)], "Cache-Control": file === "index.html" ? "no-cache" : "public, max-age=31536000, immutable" })
          return response.end(contents)
        } catch (error) { if (error.code !== "ENOENT") throw error }
      }
    }
    throw new RequestError(404, "Page not found.")
  } catch (error) {
    if (error instanceof RequestError) return send(response, error.status, { error: error.message })
    return send(response, 500, { error: "The company workspace could not complete the request." })
  }
})

server.listen(Number(process.env.PORT ?? 1424), bind)
for (const signal of ["SIGTERM", "SIGINT"]) process.on(signal, () => { server.close(); worker.stdin.end() })
