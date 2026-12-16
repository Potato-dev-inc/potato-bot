// Measures how many VNC framebuffer updates per second one hop delivers (no decoding; raw and ZRLE rects only).
// usage: node rfb-fps.mjs <ws|tcp> <host> <port> <pwfile> <raw|zrle> [secs]   (ws: host:port/websockify; pwfile: the view password)
import net from "node:net"; import fs from "node:fs";
import { DESECBCipher } from "../viewer/novnc/core/crypto/des.js";
const [,, mode, host, port, pwf, enc = "raw", secs = "8"] = process.argv;
const pw = fs.readFileSync(pwf, "utf8").trim();
let buf = Buffer.alloc(0), waiters = [];
function feed(d) { buf = Buffer.concat([buf, Buffer.from(d)]); pump(); }
function pump() { while (waiters.length && buf.length >= waiters[0].n) { const w = waiters.shift(); const b = buf.subarray(0, w.n); buf = buf.subarray(w.n); w.r(b); } }
const need = (n) => new Promise((r) => { waiters.push({ n, r }); pump(); });
let send;
if (mode === "ws") {
  const ws = new WebSocket(`ws://${host}:${port}/websockify`, ["binary"]); ws.binaryType = "arraybuffer";
  await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
  ws.onmessage = (e) => feed(e.data); send = (b) => ws.send(b);
} else {
  const s = net.connect(+port, host); s.setNoDelay(true); await new Promise((r) => s.once("connect", r));
  s.on("data", feed); send = (b) => s.write(b);
}
await need(12); send(Buffer.from("RFB 003.008\n"));
const nsec = (await need(1))[0]; const secs_ = await need(nsec);
if (!secs_.includes(2)) throw new Error("no vnc auth " + [...secs_]);
send(Buffer.from([2]));
const ch = Buffer.from(await need(16));
const key = Buffer.alloc(8); for (let i = 0; i < 8; i++) key[i] = pw.charCodeAt(i) || 0;
const resp = Buffer.from(DESECBCipher.importKey(key).encrypt(null, ch));
send(resp);
if ((await need(4)).readUInt32BE(0) !== 0) throw new Error("auth failed");
send(Buffer.from([1]));
const si = await need(24); const W = si.readUInt16BE(0), H = si.readUInt16BE(2); const nl = si.readUInt32BE(20); await need(nl);
// pixel format 32bpp
const pf = Buffer.alloc(20); pf[0] = 0; pf[4] = 32; pf[5] = 24; pf[6] = 0; pf[7] = 1; pf.writeUInt16BE(255, 8); pf.writeUInt16BE(255, 10); pf.writeUInt16BE(255, 12); pf[14] = 16; pf[15] = 8; pf[16] = 0;
send(pf);
const encs = enc === "zrle" ? [16, 1, 0] : [1, 0];
const se = Buffer.alloc(4 + 4 * encs.length); se[0] = 2; se.writeUInt16BE(encs.length, 2); encs.forEach((e, i) => se.writeInt32BE(e, 4 + 4 * i)); send(se);
const req = (inc) => { const b = Buffer.alloc(10); b[0] = 3; b[1] = inc; b.writeUInt16BE(W, 6); b.writeUInt16BE(H, 8); send(b); };
req(0);
let updates = 0, bytes = 0, rects = 0; const t0 = Date.now(), lat = [];
while (Date.now() - t0 < +secs * 1000) {
  const t1 = Date.now();
  const h = await need(4); if (h[0] !== 0) throw new Error("msg " + h[0]); const n = h.readUInt16BE(2);
  for (let i = 0; i < n; i++) {
    const r = await need(12); const w = r.readUInt16BE(4), hh = r.readUInt16BE(6), e = r.readInt32BE(8); rects++;
    if (e === 0) { bytes += w * hh * 4; await need(w * hh * 4); }
    else if (e === 1) await need(4);
    else if (e === 16) { const l = (await need(4)).readUInt32BE(0); bytes += l; await need(l); }
    else if (e < 0) {} else throw new Error("enc " + e);
  }
  updates++; req(1);
}
const dt = (Date.now() - t0) / 1000;
console.log(`${mode} ${host}:${port} ${enc}: ${(updates / dt).toFixed(1)} updates/s, ${(rects / dt).toFixed(1)} rects/s, ${(bytes / dt / 1e6).toFixed(1)} MB/s (${W}x${H})`);
process.exit(0);
