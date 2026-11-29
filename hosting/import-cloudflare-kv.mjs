// One-off: copy every key of the Cloudflare KV namespace into the SQLite KV.
//   CLOUDFLARE_API_TOKEN=... CLOUDFLARE_ACCOUNT_ID=... KV_NAMESPACE_ID=... \
//     node import-cloudflare-kv.mjs <out.sqlite>
import { SqliteKV } from "./runtime.mjs";

const { CLOUDFLARE_API_TOKEN: token, CLOUDFLARE_ACCOUNT_ID: account, KV_NAMESPACE_ID: ns } = process.env;
const out = process.argv[2];
if (!token || !account || !ns || !out) throw new Error("missing env or output path");
const api = `https://api.cloudflare.com/client/v4/accounts/${account}/storage/kv/namespaces/${ns}`;
const auth = { Authorization: `Bearer ${token}` };
const kv = new SqliteKV(out);

let cursor = "";
let n = 0;
do {
  const page = await (await fetch(`${api}/keys?limit=1000${cursor ? `&cursor=${cursor}` : ""}`, { headers: auth })).json();
  if (!page.success) throw new Error(JSON.stringify(page.errors));
  for (const k of page.result) {
    if (k.name.startsWith("rl:")) continue; // rate-limit counters
    const r = await fetch(`${api}/values/${encodeURIComponent(k.name)}`, { headers: auth });
    if (!r.ok) throw new Error(`${k.name}: HTTP ${r.status}`);
    const buf = new Uint8Array(await r.arrayBuffer());
    await kv.put(k.name, buf, k.expiration ? { expiration: k.expiration } : {});
    n++;
    console.log(`${k.name} (${buf.byteLength} bytes)`);
  }
  cursor = page.result_info?.cursor || "";
} while (cursor);
console.log(`imported ${n} keys`);
