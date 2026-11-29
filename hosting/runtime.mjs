// Minimal Workers-compatible runtime for Node 22+.
// Provides just what the VIper workers in ../cloudflare use: a KV namespace on
// SQLite, in-process Durable Objects, WebSocketPair and a 101-capable Response.

import { DatabaseSync } from "node:sqlite";

// ---------------------------------------------------------------- Response
// Node's Response rejects status 101, which workers use for WebSocket upgrades.
const NodeResponse = globalThis.Response;
class WorkerResponse extends NodeResponse {
  constructor(body, init = {}) {
    const upgrade = init && init.status === 101;
    super(body, upgrade ? { ...init, status: 200 } : init);
    this._upgrade = upgrade;
    this.webSocket = (init && init.webSocket) || null;
  }
  get status() {
    return this._upgrade ? 101 : super.status;
  }
}
for (const name of ["json", "redirect", "error"]) {
  WorkerResponse[name] = (...args) => {
    const r = NodeResponse[name](...args);
    return new WorkerResponse(r.body, { status: r.status, statusText: r.statusText, headers: r.headers });
  };
}
globalThis.Response = WorkerResponse;

// ---------------------------------------------------------------- KV
export class SqliteKV {
  constructor(file) {
    this.db = new DatabaseSync(file);
    this.db.exec(`PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;
      CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value BLOB NOT NULL, expires INTEGER);`);
    this.qGet = this.db.prepare("SELECT value, expires FROM kv WHERE key = ?");
    this.qPut = this.db.prepare(
      "INSERT INTO kv (key, value, expires) VALUES (?, ?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value, expires = excluded.expires"
    );
    this.qDel = this.db.prepare("DELETE FROM kv WHERE key = ?");
    this.qList = this.db.prepare(
      "SELECT key, expires FROM kv WHERE key >= ? AND key > ? AND (expires IS NULL OR expires > ?) ORDER BY key LIMIT ?"
    );
  }

  async get(key, opts) {
    const type = (typeof opts === "string" ? opts : opts?.type) || "text";
    const row = this.qGet.get(String(key));
    if (!row) return null;
    if (row.expires != null && row.expires <= Date.now()) {
      this.qDel.run(String(key));
      return null;
    }
    const buf = Buffer.from(row.value);
    switch (type) {
      case "json":
        return JSON.parse(buf.toString("utf8"));
      case "arrayBuffer":
        return buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength);
      case "stream":
        return new Blob([buf]).stream();
      default:
        return buf.toString("utf8");
    }
  }

  async put(key, value, opts = {}) {
    let buf;
    if (typeof value === "string") buf = Buffer.from(value, "utf8");
    else if (value instanceof ArrayBuffer) buf = Buffer.from(value);
    else if (ArrayBuffer.isView(value)) buf = Buffer.from(value.buffer, value.byteOffset, value.byteLength);
    else if (value && typeof value.getReader === "function") buf = Buffer.from(await new Response(value).arrayBuffer());
    else if (value instanceof Blob) buf = Buffer.from(await value.arrayBuffer());
    else throw new TypeError("KV put: unsupported value type");
    let expires = null;
    if (opts.expiration) expires = Number(opts.expiration) * 1000;
    else if (opts.expirationTtl) expires = Date.now() + Number(opts.expirationTtl) * 1000;
    this.qPut.run(String(key), buf, expires);
  }

  async delete(key) {
    this.qDel.run(String(key));
  }

  async list(opts = {}) {
    const prefix = opts.prefix || "";
    const limit = Math.min(Math.max(Number(opts.limit) || 1000, 1), 1000);
    const after = opts.cursor ? Buffer.from(opts.cursor, "base64url").toString("utf8") : "";
    const rows = this.qList.all(prefix, after, Date.now(), limit + 1).filter((r) => r.key.startsWith(prefix));
    const page = rows.slice(0, limit);
    const complete = rows.length <= limit;
    return {
      keys: page.map((r) => (r.expires != null ? { name: r.key, expiration: Math.floor(r.expires / 1000) } : { name: r.key })),
      list_complete: complete,
      cursor: complete ? undefined : Buffer.from(page[page.length - 1].key, "utf8").toString("base64url"),
    };
  }

  purgeExpired() {
    this.db.prepare("DELETE FROM kv WHERE expires IS NOT NULL AND expires <= ?").run(Date.now());
  }
}

// ---------------------------------------------------------------- Durable Objects
// One in-memory instance per name. The app must run as a single process.
export class DurableNamespace {
  constructor(Klass, env) {
    this.Klass = Klass;
    this.env = env;
    this.instances = new Map();
  }
  idFromName(name) {
    return { name: String(name), toString: () => String(name) };
  }
  get(id) {
    const name = id.name;
    let inst = this.instances.get(name);
    if (!inst) {
      inst = new this.Klass({ id, storage: null, waitUntil() {} }, this.env);
      this.instances.set(name, inst);
    }
    return { fetch: (input, init) => inst.fetch(input instanceof Request ? input : new Request(input, init)) };
  }
}

// ---------------------------------------------------------------- WebSockets
// Server-side end handed to the worker. It is bound to a real `ws` socket once
// the HTTP upgrade completes; sends before that are queued.
export class ShimSocket extends EventTarget {
  constructor() {
    super();
    this.real = null;
    this.queue = [];
    this.readyState = 0;
  }
  accept() {}
  bind(real) {
    this.real = real;
    this.readyState = 1;
    real.on("message", (data, isBinary) => {
      const payload = isBinary
        ? data instanceof Buffer
          ? data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength)
          : Buffer.concat(data).buffer
        : data.toString("utf8");
      const ev = new Event("message");
      ev.data = payload;
      this.dispatchEvent(ev);
    });
    real.on("close", (code, reason) => {
      this.readyState = 3;
      const ev = new Event("close");
      ev.code = code;
      ev.reason = reason?.toString?.() || "";
      ev.wasClean = true;
      this.dispatchEvent(ev);
    });
    real.on("error", () => this.dispatchEvent(new Event("error")));
    for (const [kind, a, b] of this.queue) kind === "send" ? this.send(a) : this.close(a, b);
    this.queue = [];
  }
  send(data) {
    if (!this.real) return void this.queue.push(["send", data]);
    if (this.real.readyState !== 1) throw new Error("WebSocket is not open");
    this.real.send(typeof data === "string" ? data : Buffer.from(data instanceof ArrayBuffer ? data : data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength)));
  }
  close(code, reason) {
    if (!this.real) return void this.queue.push(["close", code, reason]);
    try {
      this.real.close(code, reason);
    } catch {
      this.real.terminate();
    }
  }
}

globalThis.WebSocketPair = class WebSocketPair {
  constructor() {
    const server = new ShimSocket();
    const client = { _peer: server };
    this[0] = client;
    this[1] = server;
  }
};
