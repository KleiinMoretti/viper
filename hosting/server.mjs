// VIper web services on a plain Node host (cPanel / Passenger).
// Runs the workers in ../cloudflare unchanged on top of runtime.mjs:
//   mp.<domain>        -> mp-relay (WebSocket hub)
//   <domain>/_bot/...  -> suggestions bot HTTP API (its cron runs from cron.mjs)
//   everything else    -> marketplace + admin
// The app must run as ONE process: the relay rooms live in memory.

import http from "node:http";
import { WebSocketServer } from "ws";
import { loadEnv } from "./env.mjs";
import { DurableNamespace } from "./runtime.mjs";
import marketplace from "./workers/marketplace/worker.js";
import bot from "./workers/discord-bot/worker.js";
import relay, { MpRoom } from "./workers/mp-relay/worker.js";

const env = loadEnv();
const relayEnv = { ...env.base };
relayEnv.MP_ROOM = new DurableNamespace(MpRoom, relayEnv);
setInterval(() => env.kv.purgeExpired(), 10 * 60 * 1000).unref();

function pickWorker(host, pathname) {
  if (host.startsWith("mp.")) return { worker: relay, wenv: relayEnv, strip: "" };
  if (pathname === "/_bot" || pathname.startsWith("/_bot/")) return { worker: bot, wenv: env.bot, strip: "/_bot" };
  return { worker: marketplace, wenv: env.marketplace, strip: "" };
}

function clientIp(req) {
  const xff = (req.headers["x-forwarded-for"] || "").split(",")[0].trim();
  return xff || req.headers["x-real-ip"] || req.socket.remoteAddress || "unknown";
}

function toRequest(req) {
  const host = (req.headers.host || env.domain).toLowerCase();
  const url = new URL(req.url, `https://${host}`);
  const headers = new Headers();
  for (const [k, v] of Object.entries(req.headers)) {
    if (k.startsWith("cf-") || k === "host") continue;
    headers.set(k, Array.isArray(v) ? v.join(", ") : v);
  }
  headers.set("CF-Connecting-IP", clientIp(req));
  const hasBody = !["GET", "HEAD"].includes(req.method);
  return { host, url, headers, hasBody };
}

function ctxFor() {
  return {
    waitUntil(p) {
      Promise.resolve(p).catch((e) => console.error("[waitUntil]", e));
    },
    passThroughOnException() {},
  };
}

async function dispatch(req) {
  const { host, url, headers, hasBody } = toRequest(req);
  const { worker, wenv, strip } = pickWorker(host, url.pathname);
  if (strip) url.pathname = url.pathname.slice(strip.length) || "/";
  const request = new Request(url, {
    method: req.method,
    headers,
    body: hasBody ? req : undefined,
    duplex: hasBody ? "half" : undefined,
  });
  return worker.fetch(request, wenv, ctxFor());
}

async function writeResponse(res, response) {
  const headers = {};
  response.headers.forEach((v, k) => {
    if (k !== "set-cookie") headers[k] = v;
  });
  const cookies = response.headers.getSetCookie?.() || [];
  if (cookies.length) headers["set-cookie"] = cookies;
  res.writeHead(response.status, response.statusText || undefined, headers);
  if (!response.body) return res.end();
  for await (const chunk of response.body) res.write(chunk);
  res.end();
}

const server = http.createServer(async (req, res) => {
  try {
    await writeResponse(res, await dispatch(req));
  } catch (e) {
    console.error("[request]", req.method, req.url, e);
    if (!res.headersSent) res.writeHead(500, { "content-type": "text/plain" });
    res.end("Internal Server Error\n");
  }
});

const wss = new WebSocketServer({ noServer: true, maxPayload: 1 << 20 });
server.on("upgrade", async (req, socket, head) => {
  try {
    const response = await dispatch(req);
    const shim = response.webSocket?._peer;
    if (response.status !== 101 || !shim) {
      const body = Buffer.from(await response.text());
      socket.end(`HTTP/1.1 ${response.status} ${response.statusText || "Error"}\r\nContent-Length: ${body.length}\r\nConnection: close\r\n\r\n` + body);
      return;
    }
    wss.handleUpgrade(req, socket, head, (ws) => shim.bind(ws));
  } catch (e) {
    console.error("[upgrade]", e);
    socket.destroy();
  }
});

server.listen(process.env.PORT || 8787, () => console.log(`[viper-hosting] listening on ${process.env.PORT || 8787}`));
