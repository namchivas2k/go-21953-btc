// scan.ts — Bun CLI điều phối, PORT logic từ bản browser:
//   base = SHA256(seed) (seed ngẫu nhiên, lưu state để resume như localStorage);
//   N worker, worker i khởi động ở base+offset+i, stride = N (interleave);
//   offset lũy tiến (resume lần sau). Trúng -> kiểm chứng -> ghi file -> thoát.
//
// Dùng:
//   bun run scan.ts --targets <file.json> [--cores N] [--reset] [--no-state]
//                   [--state sat-state.json] [--out found.json]
//
// --targets nhận: {"wallets":[{"address","x"}...]} (output của `go run ./cmd/gen`)
//            hoặc {"xs":["<hex toạ độ X>", ...], "addrs":["..."]?}
// Công cụ dò trên ĐÚNG tập mục tiêu mày đưa vào — hãy dùng ví tự sinh để thử nghiệm.
import { createHash, randomBytes } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { cpus } from "node:os";
import { affine, fromHex, mul, toHex64 } from "./ec.ts";

function arg(name: string, def?: string): string | undefined {
  const i = process.argv.indexOf("--" + name);
  if (i >= 0 && i + 1 < process.argv.length) return process.argv[i + 1];
  return def;
}
const has = (name: string) => process.argv.includes("--" + name);

// const targetsPath = arg("targets");
// if (!targetsPath) { console.error("Thiếu --targets <file.json>"); process.exit(1); }
const targetsPath = './target.json'
const statePath = arg("state", "sat-state.json")!;
const outPath = arg("out", "found.json")!;
const noState = has("no-state");
const cores = Math.max(1, +(arg("cores") ?? (globalThis.navigator?.hardwareConcurrency || cpus().length)));

// ----- nạp mục tiêu -----
const traw = JSON.parse(readFileSync(targetsPath!, "utf8"));
let xs: string[], addrs: string[] | undefined;
if (Array.isArray(traw.wallets)) {
  xs = traw.wallets.map((w: any) => String(w.x).replace(/^0x/i, "").padStart(64, "0"));
  addrs = traw.wallets.map((w: any) => w.address);
} else if (Array.isArray(traw.xs)) {
  xs = traw.xs.map((h: string) => h.replace(/^0x/i, "").padStart(64, "0"));
  addrs = traw.addrs;
} else { console.error("targets.json cần .wallets[] hoặc .xs[]"); process.exit(1); }
const txSet = new Set(xs.map((h) => fromHex(h)));

// ----- seed/offset (resume như localStorage của bản browser) -----
let seed: string, offset = 0;
if (noState) {
  seed = randomBytes(16).toString("hex");
} else if (!has("reset") && existsSync(statePath)) {
  const st = JSON.parse(readFileSync(statePath, "utf8"));
  seed = st.seed; offset = Number(st.offset || 0) || 0;
} else {
  seed = randomBytes(16).toString("hex");
  offset = 0;
}
const saveState = () => { if (!noState) writeFileSync(statePath, JSON.stringify({ seed, offset })); };
// base = SHA256(seed) -> bigint 256-bit
let base = 0n;
for (const b of createHash("sha256").update(seed).digest()) base = (base << 8n) | BigInt(b);

console.log(`Mục tiêu : ${xs.length} ví | cores: ${cores} | stride: ${cores}`);
console.log(`base     : ${toHex64(base)} (seed ${seed})`);
console.log(`offset   : ${offset}${noState ? " (không lưu state)" : ` (resume từ ${statePath})`}`);
console.log(`Dò tới khi khớp một ví thì dừng (Ctrl+C để dừng — lần sau chạy tiếp)...\n`);

// ----- workers -----
const workers: Worker[] = [];
const workerURL = new URL("./worker.ts", import.meta.url).href;
for (let i = 0; i < cores; i++) {
  const w = new Worker(workerURL, { type: "module" });
  w.addEventListener("message", (e: MessageEvent) => onMsg(e.data));
  w.postMessage({ cmd: "targets", xs });
  w.postMessage({ cmd: "start", startK: (base + BigInt(offset) + BigInt(i)).toString(16), step: cores });
  workers.push(w);
}

let stopped = false;
function stopAll() {
  stopped = true;
  for (const w of workers) { try { w.postMessage({ cmd: "stop" }); w.terminate(); } catch { } }
}

let lastK: string | null = null;
function onMsg(d: any) {
  if (d.type === "tick") { offset += d.n; if (d.k) lastK = d.k; }
  else if (d.type === "hit") onHit(d.key, d.x);
  else if (d.type === "err") console.error("worker lỗi:", d.msg);
}

function onHit(keyHex: string, matchX: string) {
  if (stopped) return;
  stopAll();
  // kiểm chứng: dựng lại public key từ private key tìm được.
  const gotX = affine(mul(fromHex(keyHex)))[0].toString(16).padStart(64, "0");
  const verified = gotX === matchX.padStart(64, "0");
  const idx = xs.indexOf(matchX.padStart(64, "0"));
  const address = addrs && idx >= 0 ? addrs[idx] : "";
  const rec = { key: keyHex.padStart(64, "0"), x: matchX.padStart(64, "0"), address, verified };
  writeFileSync(outPath, JSON.stringify(rec, null, 2));
  saveState();
  console.log("\n=== TRÚNG ===");
  console.log("  ví         :", address || "(không rõ địa chỉ)");
  console.log("  private key:", rec.key);
  console.log("  verify     :", verified ? "KHỚP" : "KHÔNG khớp (lỗi logic)");
  console.log("  đã lưu     :", outPath);
  process.exit(0);
}

// ----- vòng in tốc độ + lưu state -----
let lastOffset = offset, lastT = Date.now();
setInterval(() => {
  if (stopped) return;
  const now = Date.now(), dt = (now - lastT) / 1000;
  const rate = dt > 0 ? (offset - lastOffset) / dt : 0;
  lastOffset = offset; lastT = now;
  process.stdout.write(`\rĐã dò ${offset.toLocaleString("vi-VN")} key, ${Math.round(rate).toLocaleString("vi-VN")} key/s, ${cores} worker   `);
  saveState();
}, 1000);

process.on("SIGINT", () => { stopAll(); saveState(); console.log("\nDừng. offset đã lưu."); process.exit(0); });
