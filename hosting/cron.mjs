// Runs the suggestions bot's scheduled handler once. Called every minute by cron:
//   * * * * * cd ~/viper-hosting && node cron.mjs >> ~/logs/viper-cron.log 2>&1
import "./runtime.mjs";
import { loadEnv } from "./env.mjs";
import bot from "./workers/discord-bot/worker.js";

const env = loadEnv();
const pending = [];
await bot.scheduled({ cron: "* * * * *", scheduledTime: Date.now() }, env.bot, {
  waitUntil: (p) => pending.push(p),
  passThroughOnException() {},
});
await Promise.allSettled(pending);
