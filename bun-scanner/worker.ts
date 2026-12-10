/// <reference lib="webworker" />
// worker.ts — một worker dò, PORT NGUYÊN logic từ bản browser:
//   stride W = số worker; mỗi worker đi k, k+W, k+2W, ... (interleave, không chồng).
//   cửa sổ WIN điểm -> Montgomery batch inversion (1 nghịch đảo cho cả cửa sổ) -> so Set.
import { jaddA, mul, inv, affine, fromHex, P, type J } from "./ec.ts";

const WIN = 256;            // số điểm mỗi cửa sổ (chi phí 1 nghịch đảo chia đều)
const WINDOWS_PER_TICK = 8; // số cửa sổ mỗi lần "nhả" event loop

let running = false;
let TXSET: Set<bigint> | null = null;

declare const self: DedicatedWorkerGlobalScope;

self.onmessage = (e: MessageEvent) => {
  const d = e.data;
  if (d.cmd === "stop") { running = false; return; }
  if (d.cmd === "pub") { // kiểm chứng: trả toạ độ X của k*G
    try { postMessage({ type: "pub", x: affine(mul(fromHex(d.k)))[0].toString(16) }); }
    catch (err) { postMessage({ type: "err", msg: String(err) }); }
    return;
  }
  if (d.cmd === "targets") {
    TXSET = new Set((d.xs as string[]).map((h) => fromHex(h)));
    postMessage({ type: "ready" });
    return;
  }
  if (d.cmd !== "start") return;
  if (!TXSET) { postMessage({ type: "err", msg: "chưa có mục tiêu" }); return; }

  const W = BigInt(d.step || 1);
  let k = fromHex(d.startK);
  let R: J, SX: bigint, SY: bigint;
  try { R = mul(k); const S = affine(mul(W)); SX = S[0]; SY = S[1]; } // bước nhảy = W*G
  catch (err) { postMessage({ type: "err", msg: String(err) }); return; }

  running = true;
  const tick = () => {
    if (!running) return;
    let processed = 0, sampleK: bigint | null = null, sampleX: bigint | null = null;
    for (let w = 0; w < WINDOWS_PER_TICK; w++) {
      const xs = new Array<bigint>(WIN), zs = new Array<bigint>(WIN), winStart = k;
      let skip: Set<number> | null = null;
      for (let i = 0; i < WIN; i++) {
        xs[i] = R[0]; let z = R[2]; if (z === 0n) { z = 1n; (skip || (skip = new Set())).add(i); } zs[i] = z;
        R = jaddA(R[0], R[1], R[2], SX, SY); k += W;
      }
      const pre = new Array<bigint>(WIN); let acc = 1n;
      for (let i = 0; i < WIN; i++) { pre[i] = acc; acc = acc * zs[i] % P; }
      let ia = inv(acc);
      for (let i = WIN - 1; i >= 0; i--) {
        const zinv = ia * pre[i] % P; ia = ia * zs[i] % P;
        if (skip && skip.has(i)) continue;
        const z2 = zinv * zinv % P, ax = xs[i] * z2 % P;
        if (sampleX === null) { sampleK = winStart + BigInt(i) * W; sampleX = ax; }
        if (TXSET!.has(ax)) {
          postMessage({ type: "hit", key: (winStart + BigInt(i) * W).toString(16), x: ax.toString(16) });
          running = false; return;
        }
      }
      processed += WIN;
    }
    postMessage({
      type: "tick", n: processed,
      k: sampleK === null ? null : sampleK.toString(16),
      x: sampleX === null ? null : sampleX.toString(16),
    });
    setTimeout(tick, 0);
  };
  tick();
};
