// Palm Protocol v2 服务端集成烟雾测试（Node 24 原生 WebSocket，零依赖）。
// 用法：node scripts/ws-test.mjs [host:port] [optional_pair_token]
// 示例：node scripts/ws-test.mjs 127.0.0.1:8787 <one_time_token>

const target = process.argv[2] ?? "127.0.0.1:8787";
const pairToken = process.argv[3] ?? "";
const HTTP_BASE = `http://${target}`;
const WS_URL = `ws://${target}/ws`;

let pass = 0;
let fail = 0;

function ok(name, cond, detail = "") {
  if (cond) {
    pass++;
    console.log(`  PASS  ${name}`);
  } else {
    fail++;
    console.log(`  FAIL  ${name} ${detail}`);
  }
}

function connect() {
  const ws = new WebSocket(WS_URL);
  ws.binaryType = "arraybuffer";
  const queue = [];
  const waiters = [];
  ws.addEventListener("message", (m) => {
    if (typeof m.data !== "string") return;
    const v = JSON.parse(m.data);
    const w = waiters.findIndex((f) => f.pred(v));
    if (w >= 0) {
      waiters.splice(w, 1)[0].resolve(v);
    } else {
      queue.push(v);
    }
  });
  const next = (pred, timeoutMs = 3000, label = "") =>
    new Promise((resolve, reject) => {
      const i = queue.findIndex(pred);
      if (i >= 0) return resolve(queue.splice(i, 1)[0]);
      const t = setTimeout(() => reject(new Error(`timeout waiting: ${label}`)), timeoutMs);
      waiters.push({
        pred,
        resolve: (v) => {
          clearTimeout(t);
          resolve(v);
        },
      });
    });
  const open = new Promise((res, rej) => {
    ws.addEventListener("open", res);
    ws.addEventListener("error", () => rej(new Error("ws error")));
  });
  return {
    ws,
    open,
    next,
    send: (o) => ws.send(JSON.stringify(o)),
    sendBin: (u8) => ws.send(u8),
  };
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function main() {
  console.log(`\n[1] GET ${HTTP_BASE}/health`);
  const health = await (await fetch(`${HTTP_BASE}/health`)).json();
  ok("health protocol=2", health.service === "palm" && health.protocol === 2, JSON.stringify(health));

  console.log("\n[2] hello (protocol=2) -> welcome");
  const c1 = connect();
  await c1.open;
  c1.send({
    type: "hello",
    protocol: 2,
    device_id: "palm-web-ws-test",
    device_name: "Web WS Test",
    platform: "web",
    app_version: "2.2.3",
  });
  const welcome = await c1.next((v) => v.type === "welcome", 3000, "welcome");
  ok("welcome protocol=2", welcome.protocol === 2 && typeof welcome.server_id === "string");
  ok("welcome prefs", typeof welcome.prefs?.natural_scroll === "boolean");

  console.log("\n[3] ping / pong before auth");
  const ts = Date.now();
  c1.send({ type: "ping", ts });
  const pong = await c1.next((v) => v.type === "pong", 3000, "pong");
  ok("pong echoes ts", pong.ts === ts);

  console.log("\n[4] unauthenticated control message -> not_paired error & close");
  c1.send({ type: "key_tap", key: "esc" });
  const err = await c1.next((v) => v.type === "error", 3000, "not_paired");
  ok("not_paired error", err.code === "not_paired", JSON.stringify(err));
  c1.ws.close();
  await sleep(150);

  if (pairToken) {
    console.log("\n[5] pair_token -> pair_ok -> binary v2 frames -> pair_cred reconnect");
    const c2 = connect();
    await c2.open;
    c2.send({
      type: "hello",
      protocol: 2,
      device_id: "palm-web-ws-test",
      device_name: "Web WS Test",
      platform: "web",
      app_version: "2.2.3",
    });
    await c2.next((v) => v.type === "welcome", 3000, "welcome");
    c2.send({ type: "pair_token", token: pairToken });
    const pok = await c2.next((v) => v.type === "pair_ok" || v.type === "pair_err", 3000, "pair_ok");
    ok("pair_ok issued cred", pok.type === "pair_ok" && typeof pok.cred === "string", JSON.stringify(pok));

    if (pok.type === "pair_ok") {
      // Binary Q4 frames: move (5B), scroll (6B), button (4B), pinch (4B), gesture (3B)
      c2.sendBin(new Uint8Array([0x01, 0x08, 0x00, 0xfc, 0xff]));
      c2.sendBin(new Uint8Array([0x02, 0x07, 0x00, 0x00, 0x00, 0x00]));
      c2.sendBin(new Uint8Array([0x04, 0x07, 0x00, 0x00]));
      await sleep(150);
      ok("binary v2 frames accepted", c2.ws.readyState === WebSocket.OPEN);

      if (pok.file_token) {
        const filesRes = await fetch(`${HTTP_BASE}/api/files`, {
          headers: { Authorization: `Bearer ${pok.file_token}` },
        });
        ok("GET /api/files authorized", filesRes.ok, `status=${filesRes.status}`);
      }
      c2.ws.close();
      await sleep(150);

      // Reconnect with saved cred
      const c3 = connect();
      await c3.open;
      c3.send({
        type: "hello",
        protocol: 2,
        device_id: "palm-web-ws-test",
        device_name: "Web WS Test",
        platform: "web",
        app_version: "2.2.3",
      });
      await c3.next((v) => v.type === "welcome", 3000, "welcome");
      c3.send({ type: "pair_cred", cred: pok.cred });
      const pok2 = await c3.next((v) => v.type === "pair_ok" || v.type === "pair_err", 3000, "cred pair_ok");
      ok("pair_cred reconnect succeeded", pok2.type === "pair_ok", JSON.stringify(pok2));
      c3.ws.close();
    }
  } else {
    console.log("\n[5] pair_request -> pair_pending (pass a one-time token as argv[3] to test full active session)");
    const c2 = connect();
    await c2.open;
    c2.send({
      type: "hello",
      protocol: 2,
      device_id: "palm-web-ws-test",
      device_name: "Web WS Test",
      platform: "web",
      app_version: "2.2.3",
    });
    await c2.next((v) => v.type === "welcome", 3000, "welcome");
    c2.send({ type: "pair_request" });
    const pending = await c2.next((v) => v.type === "pair_pending" || v.type === "pair_err", 3000, "pair_pending");
    ok("pair_pending with 6-digit code", pending.type === "pair_pending" && pending.code.length === 6, JSON.stringify(pending));
    c2.ws.close();
  }

  console.log(`\nSummary: ${pass} passed, ${fail} failed`);
  process.exit(fail ? 1 : 0);
}

main().catch((e) => {
  console.error("ws-test failed:", e);
  process.exit(1);
});
