// Server-side KV tool (runs next to server.mjs, same SQLite store).
//   node kv-cli.mjs put <key>   < file      (stdin is the value)
//   node kv-cli.mjs get <key>   > file
//   node kv-cli.mjs delete <key>
//   node kv-cli.mjs list [prefix]
import { loadEnv } from "./env.mjs";

const [cmd, key] = process.argv.slice(2);
const { kv } = loadEnv();
const readStdin = async () => {
  const parts = [];
  for await (const c of process.stdin) parts.push(c);
  return Buffer.concat(parts);
};
if (cmd === "put" && key) {
  const buf = await readStdin();
  await kv.put(key, buf);
  console.log(`put ${key} (${buf.length} bytes)`);
} else if (cmd === "get" && key) {
  const v = await kv.get(key, "arrayBuffer");
  if (v == null) process.exit(2);
  process.stdout.write(Buffer.from(v));
} else if (cmd === "delete" && key) {
  await kv.delete(key);
} else if (cmd === "list") {
  let cursor;
  do {
    const r = await kv.list({ prefix: key || "", cursor });
    for (const k of r.keys) console.log(k.name);
    cursor = r.cursor;
  } while (cursor);
} else {
  console.error("usage: kv-cli.mjs put|get|delete <key> | list [prefix]");
  process.exit(1);
}
