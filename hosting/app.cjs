// Passenger entry point (it loads CommonJS startup files); the app itself is ESM.
import("./server.mjs").catch((e) => {
  console.error(e);
  process.exit(1);
});
