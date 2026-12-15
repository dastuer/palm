// Palm Web PWA v2 unit & cross-platform golden-vector test suite.
// Zero dependencies: uses Node 24 built-in node:test, node:assert/strict, and native TS type stripping.
// Usage: node scripts/test.mjs

import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { registerHooks } from "node:module";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

// Resolve extensionless relative imports (e.g. "./proto") to "./proto.ts" under Node 24 TS stripping.
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (
      (specifier.startsWith("./") || specifier.startsWith("../")) &&
      !specifier.endsWith(".ts") &&
      !specifier.endsWith(".js") &&
      !specifier.endsWith(".mjs") &&
      context.parentURL
    ) {
      const parentDir = dirname(fileURLToPath(context.parentURL));
      const candidate = resolve(parentDir, `${specifier}.ts`);
      if (existsSync(candidate)) {
        return { url: pathToFileURL(candidate).href, shortCircuit: true };
      }
    }
    return nextResolve(specifier, context);
  },
});

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const vectorsPath = resolve(root, "..", "spec", "gesture-vectors.json");
const vectors = JSON.parse(readFileSync(vectorsPath, "utf8"));

const proto = await import("../src/proto.ts");
const gesture = await import("../src/gesture.ts");
const settingsMod = await import("../src/settings.ts");
const wsMod = await import("../src/ws.ts");

const {
  BTN,
  BTN_ACTION,
  FRAME,
  GESTURE_DIR,
  ScrollPhase,
  buttonFrame,
  encodeFilenameRfc3986,
  extractFirstHttpUrl,
  formatBytes,
  formatCode6,
  gestureFrame,
  moveFrame,
  parsePairUri,
  pinchFrame,
  scrollFrame,
  toQ4,
} = proto;

const { GestureEngine, GestureMath, classifyRailSwipe } = gesture;

function toHex(u8) {
  return Array.from(u8, (b) => b.toString(16).padStart(2, "0")).join("");
}

function createHarness(overrides = {}, initialOpts = {}) {
  let clockMs = 1000;
  let nextTimerId = 1;
  const timers = new Map();
  const frames = [];
  const haptics = [];
  const huds = [];
  const drags = [];
  let singleClicks = 0;

  const engine = new GestureEngine(
    {
      sendBinary: (f) => frames.push(new Uint8Array(f)),
      onHaptic: (c) => haptics.push(c),
      onGestureHud: (l) => huds.push(l),
      onDragChanged: (d) => drags.push(d),
      onSingleClickCompleted: () => {
        singleClicks++;
      },
      nowMs: () => clockMs,
      setTimer: (fn, ms) => {
        const id = nextTimerId++;
        timers.set(id, { at: clockMs + ms, fn });
        return id;
      },
      clearTimer: (id) => {
        timers.delete(id);
      },
      ...overrides,
    },
    initialOpts,
  );

  const advance = (ms) => {
    const target = clockMs + ms;
    while (true) {
      let earliestId = null;
      let earliestAt = Infinity;
      for (const [id, t] of timers) {
        if (t.at <= target && t.at < earliestAt) {
          earliestAt = t.at;
          earliestId = id;
        }
      }
      if (earliestId === null) break;
      const t = timers.get(earliestId);
      timers.delete(earliestId);
      clockMs = t.at;
      t.fn();
    }
    clockMs = target;
  };

  return {
    engine,
    frames,
    haptics,
    huds,
    drags,
    get singleClicks() {
      return singleClicks;
    },
    get nowMs() {
      return clockMs;
    },
    advance,
  };
}

// ===========================================================================
// 1. Cross-platform Golden Vectors (spec/gesture-vectors.json)
// ===========================================================================

test("golden vectors: binary move_frames", () => {
  for (const v of vectors.move_frames) {
    const bytes = moveFrame(toQ4(v.dx), toQ4(v.dy));
    assert.equal(bytes.length, 5);
    assert.equal(toHex(bytes), v.bytes_hex);
  }
});

test("golden vectors: binary scroll_frames", () => {
  for (const v of vectors.scroll_frames) {
    const bytes = scrollFrame(v.phase, toQ4(v.dx), toQ4(v.dy));
    assert.equal(bytes.length, 6);
    assert.equal(toHex(bytes), v.bytes_hex);
  }
});

test("golden vectors: binary button_frames", () => {
  for (const v of vectors.button_frames) {
    const bytes = buttonFrame(v.btn, v.action, v.count);
    assert.equal(bytes.length, 4);
    assert.equal(toHex(bytes), v.bytes_hex);
  }
});

test("golden vectors: binary pinch_frames", () => {
  for (const v of vectors.pinch_frames) {
    const bytes = pinchFrame(v.phase, v.delta_permille);
    assert.equal(bytes.length, 4);
    assert.equal(toHex(bytes), v.bytes_hex);
  }
});

test("golden vectors: binary gesture_frames", () => {
  for (const v of vectors.gesture_frames) {
    const bytes = gestureFrame(v.fingers, v.direction);
    assert.equal(bytes.length, 3);
    assert.equal(toHex(bytes), v.bytes_hex);
  }
});

test("golden vectors: acceleration_curve samples", () => {
  const sens = vectors.acceleration_curve.sens;
  for (const s of vectors.acceleration_curve.samples) {
    const gain = GestureMath.accelGain(s.speed_dp_per_sec, sens, true);
    assert.ok(
      Math.abs(gain - s.expected_gain) <= s.tolerance,
      `speed=${s.speed_dp_per_sec}: got ${gain}, expected ${s.expected_gain} ± ${s.tolerance}`,
    );
  }
  assert.equal(GestureMath.accelGain(500, 1.5, false), 1.5);
});

// ===========================================================================
// 2. URI Parsing, RFC 3986 Filename Encoding, URL Extraction & Formatting
// ===========================================================================

test("parsePairUri handles palm://, http(s)://, bare t=, and host:port", () => {
  const p1 = parsePairUri(
    "palm://pair?h=192.168.1.42&p=9000&t=abcdef123456&id=srv-1&n=My%20MacBook",
  );
  assert.deepEqual(p1, {
    host: "192.168.1.42",
    port: 9000,
    address: "192.168.1.42:9000",
    token: "abcdef123456",
    serverId: "srv-1",
    serverName: "My MacBook",
  });

  const p2 = parsePairUri("http://192.168.1.10:8787/#t=deadbeef99&id=s2&n=Studio");
  assert.deepEqual(p2, {
    host: "192.168.1.10",
    port: 8787,
    address: "192.168.1.10:8787",
    token: "deadbeef99",
    serverId: "s2",
    serverName: "Studio",
  });

  const p3 = parsePairUri("https://10.0.0.5/?t=tok777");
  assert.equal(p3?.host, "10.0.0.5");
  assert.equal(p3?.port, 8787);
  assert.equal(p3?.token, "tok777");

  const p4 = parsePairUri("t=onlytoken123", "192.168.2.8:8787");
  assert.equal(p4?.address, "192.168.2.8:8787");
  assert.equal(p4?.token, "onlytoken123");

  const p5 = parsePairUri("192.168.1.25");
  assert.equal(p5?.address, "192.168.1.25:8787");
  assert.equal(p5?.token, null);

  const p6 = parsePairUri("mac.local:8888");
  assert.equal(p6?.address, "mac.local:8888");
  assert.equal(p6?.port, 8888);

  assert.equal(parsePairUri("   "), null);
});

test("encodeFilenameRfc3986 preserves unreserved ASCII and UTF-8 encodes CJK/symbols", () => {
  assert.equal(encodeFilenameRfc3986("AZaz09-._~"), "AZaz09-._~");
  const encoded = encodeFilenameRfc3986("项目报告 (终版) 100%.pdf");
  assert.ok(!encoded.includes(" "));
  assert.equal(decodeURIComponent(encoded), "项目报告 (终版) 100%.pdf");
  assert.ok(encoded.includes("%28") && encoded.includes("%29") && encoded.includes("%25"));
});

test("extractFirstHttpUrl matches Android ShareLinkExtractor rules", () => {
  assert.equal(
    extractFirstHttpUrl("【精彩视频】https://b23.tv/abc123 复制打开"),
    "https://b23.tv/abc123",
  );
  assert.equal(
    extractFirstHttpUrl("看这里: https://en.wikipedia.org/wiki/Rust_(programming_language)."),
    "https://en.wikipedia.org/wiki/Rust_(programming_language)",
  );
  assert.equal(
    extractFirstHttpUrl("链接（http://example.com/a?x=1&y=2），请查收"),
    "http://example.com/a?x=1&y=2",
  );
  assert.equal(extractFirstHttpUrl("没有链接的纯文本"), null);
  assert.equal(extractFirstHttpUrl("https://-badhost/test"), null);
});

test("formatBytes, formatCode6, and settings gesture labels", () => {
  assert.equal(formatBytes(512), "512 B");
  assert.equal(formatBytes(1536), "1.5 KB");
  assert.equal(formatBytes(2.5 * 1024 * 1024), "2.5 MB");
  assert.equal(formatCode6("482917"), "482 917");
  assert.equal(settingsMod.gestureLabel("mission_control"), "调度中心");
  assert.equal(settingsMod.gestureLabel("none"), "无动作");
  assert.equal(settingsMod.GESTURE_OPTION_GROUPS.length, 3);
});

// ===========================================================================
// 3. GestureEngine State Machine Tests
// ===========================================================================

test("single tap suppresses click drift inside dead zone and emits left click", () => {
  const h = createHarness();
  h.engine.pointerDown(1, 100, 100);
  h.advance(30);
  h.engine.pointerMove(1, 101.5, 101.5); // dist ~2.12 < 3.2 dead zone
  h.advance(40);
  h.engine.pointerUp(1, 101.5, 101.5);

  assert.equal(h.frames.length, 1);
  assert.deepEqual(Array.from(h.frames[0]), [FRAME.BUTTON, BTN.LEFT, BTN_ACTION.CLICK, 0]);
  assert.equal(h.engine.lastTapStreak, 1);
  assert.equal(h.singleClicks, 1);
});

test("double tap and triple tap increment tapStreak cleanly within window", () => {
  const h = createHarness();
  for (let i = 1; i <= 3; i++) {
    h.engine.pointerDown(i, 100, 100);
    h.advance(40);
    h.engine.pointerUp(i, 100, 100);
    assert.equal(h.engine.lastTapStreak, i);
    h.advance(100); // within 270ms MULTI_TAP_WINDOW_SEC
  }
  assert.equal(h.frames.length, 3);
  for (const f of h.frames) {
    assert.deepEqual(Array.from(f), [FRAME.BUTTON, BTN.LEFT, BTN_ACTION.CLICK, 0]);
  }
});

test("tap-and-drag (double-tap hold + move) holds left button and releases on lift", () => {
  const h = createHarness();
  // First tap
  h.engine.pointerDown(1, 100, 100);
  h.advance(40);
  h.engine.pointerUp(1, 100, 100);
  // Second tap within window, then move past DEAD_ZONE_DP
  h.advance(80);
  h.engine.pointerDown(2, 102, 100);
  h.advance(16);
  h.engine.pointerMove(2, 115, 100);
  assert.equal(h.engine.isDragging, true);
  h.advance(16);
  h.engine.pointerMove(2, 130, 105);
  h.advance(16);
  h.engine.pointerUp(2, 130, 105);
  assert.equal(h.engine.isDragging, false);

  const btnFrames = h.frames.filter((f) => f[0] === FRAME.BUTTON).map((f) => Array.from(f));
  assert.deepEqual(btnFrames, [
    [FRAME.BUTTON, BTN.LEFT, BTN_ACTION.CLICK, 0],
    [FRAME.BUTTON, BTN.LEFT, BTN_ACTION.DOWN, 0],
    [FRAME.BUTTON, BTN.LEFT, BTN_ACTION.UP, 0],
  ]);
  const moveFrames = h.frames.filter((f) => f[0] === FRAME.MOVE);
  assert.ok(moveFrames.length >= 2);
  assert.deepEqual(h.drags, [true, false]);
});

test("long-press drag starts after longPressMs and releases on lift", () => {
  const h = createHarness({}, { longPressDrag: true, longPressMs: 420 });
  h.engine.pointerDown(1, 80, 80);
  h.advance(300);
  assert.equal(h.engine.isDragging, false);
  h.advance(130); // total 430ms >= 420ms
  assert.equal(h.engine.isDragging, true);
  h.engine.pointerMove(1, 100, 90);
  h.advance(16);
  h.engine.pointerUp(1, 100, 90);
  assert.equal(h.engine.isDragging, false);

  const btnFrames = h.frames.filter((f) => f[0] === FRAME.BUTTON).map((f) => Array.from(f));
  assert.deepEqual(btnFrames, [
    [FRAME.BUTTON, BTN.LEFT, BTN_ACTION.DOWN, 0],
    [FRAME.BUTTON, BTN.LEFT, BTN_ACTION.UP, 0],
  ]);
});

test("two-finger tap emits Cancelled scroll + right click", () => {
  const h = createHarness();
  h.engine.pointerDown(1, 100, 100);
  h.advance(10);
  h.engine.pointerDown(2, 140, 100);
  h.advance(60);
  h.engine.pointerUp(1, 100, 100);
  h.advance(10);
  h.engine.pointerUp(2, 140, 100);

  const scrollPhases = h.frames.filter((f) => f[0] === FRAME.SCROLL).map((f) => f[1]);
  assert.deepEqual(scrollPhases, [ScrollPhase.MayBegin, ScrollPhase.Cancelled]);
  const btnFrames = h.frames.filter((f) => f[0] === FRAME.BUTTON).map((f) => Array.from(f));
  assert.deepEqual(btnFrames, [[FRAME.BUTTON, BTN.RIGHT, BTN_ACTION.CLICK, 1]]);
});

test("two-finger scroll lifecycle, inertia coasting, and immediate touch-down cancel", () => {
  const h = createHarness();
  h.engine.pointerDown(1, 100, 200);
  h.engine.pointerDown(2, 150, 200);
  for (let i = 1; i <= 5; i++) {
    h.advance(12);
    h.engine.batchMove([
      { id: 1, x: 100, y: 200 - i * 12 },
      { id: 2, x: 150, y: 200 - i * 12 },
    ]);
  }
  h.advance(10);
  h.engine.pointerUp(1, 100, 140);
  h.engine.pointerUp(2, 150, 140);

  assert.equal(h.engine.isInertiaActive, true);
  // Tick inertia once
  h.advance(16);
  assert.equal(h.engine.tickInertia(), true);

  // Touching down immediately cancels inertia with ScrollPhase.Cancelled
  h.engine.pointerDown(3, 120, 120);
  assert.equal(h.engine.isInertiaActive, false);
  h.engine.pointerUp(3, 120, 120);

  const phases = h.frames.filter((f) => f[0] === FRAME.SCROLL).map((f) => f[1]);
  assert.equal(phases[0], ScrollPhase.MayBegin);
  assert.ok(phases.includes(ScrollPhase.Began));
  assert.ok(phases.includes(ScrollPhase.Changed));
  assert.ok(phases.includes(ScrollPhase.Ended));
  assert.ok(phases.includes(ScrollPhase.MomentumBegin));
  assert.ok(phases.includes(ScrollPhase.MomentumChanged));
  assert.equal(phases[phases.length - 1], ScrollPhase.Cancelled);

  // Also test full coast-to-stop emitting MomentumEnd
  const h2 = createHarness();
  h2.engine.pointerDown(1, 100, 200);
  h2.engine.pointerDown(2, 150, 200);
  for (let i = 1; i <= 4; i++) {
    h2.advance(16);
    h2.engine.batchMove([
      { id: 1, x: 100, y: 200 - i * 8 },
      { id: 2, x: 150, y: 200 - i * 8 },
    ]);
  }
  h2.engine.pointerUp(1, 100, 168);
  h2.engine.pointerUp(2, 150, 168);
  assert.equal(h2.engine.isInertiaActive, true);
  let steps = 0;
  while (h2.engine.isInertiaActive && steps < 300) {
    h2.advance(16);
    h2.engine.tickInertia();
    steps++;
  }
  assert.equal(h2.engine.isInertiaActive, false);
  const endPhases = h2.frames.filter((f) => f[0] === FRAME.SCROLL).map((f) => f[1]);
  assert.equal(endPhases[endPhases.length - 1], ScrollPhase.MomentumEnd);
});

test("two-finger opposing pinch emits pinch frames; disabled pinch falls back to scroll", () => {
  const h = createHarness({}, { pinchToZoom: true });
  h.engine.pointerDown(1, 100, 100);
  h.engine.pointerDown(2, 160, 100);
  h.advance(16);
  // Move fingers radially outward in opposite directions (startDist=60, curDist=100, delta=40)
  h.engine.batchMove([
    { id: 1, x: 80, y: 100 },
    { id: 2, x: 180, y: 100 },
  ]);
  h.advance(16);
  h.engine.batchMove([
    { id: 1, x: 70, y: 100 },
    { id: 2, x: 190, y: 100 },
  ]);
  h.engine.pointerUp(1, 70, 100);
  h.engine.pointerUp(2, 190, 100);

  const pinchFrames = h.frames.filter((f) => f[0] === FRAME.PINCH);
  assert.ok(pinchFrames.length >= 3);
  assert.equal(pinchFrames[0][1], ScrollPhase.Began);
  assert.equal(pinchFrames[1][1], ScrollPhase.Changed);
  assert.equal(pinchFrames[pinchFrames.length - 1][1], ScrollPhase.Ended);

  // Verify classifier returns scroll/undecided when pinchToZoom=false
  assert.equal(
    GestureMath.classifyTwoFinger(100, 100, 160, 100, 80, 100, 180, 100, false),
    "undecided",
  );
});

test("three-finger tap dispatches look_up, middle_click, app_switcher, and off", () => {
  let lookUps = 0;
  let switchers = 0;
  const h = createHarness(
    {
      onThreeFingerLookUp: () => lookUps++,
      onThreeFingerOpenSwitcher: () => switchers++,
    },
    { threeFingerTap: "look_up" },
  );

  const tapThree = () => {
    h.engine.pointerDown(1, 100, 100);
    h.engine.pointerDown(2, 130, 100);
    h.engine.pointerDown(3, 160, 100);
    h.advance(50);
    h.engine.pointerUp(1, 100, 100);
    h.engine.pointerUp(2, 130, 100);
    h.engine.pointerUp(3, 160, 100);
    h.advance(50);
  };

  tapThree();
  assert.equal(lookUps, 1);

  h.engine.setOptions({ threeFingerTap: "middle_click" });
  tapThree();
  const mid = h.frames.filter((f) => f[0] === FRAME.BUTTON && f[1] === BTN.MIDDLE);
  assert.equal(mid.length, 1);

  h.engine.setOptions({ threeFingerTap: "app_switcher" });
  tapThree();
  assert.equal(switchers, 1);

  h.engine.setOptions({ threeFingerTap: "off" });
  const beforeBtns = h.frames.filter((f) => f[0] === FRAME.BUTTON || f[0] === FRAME.GESTURE).length;
  tapThree();
  const afterBtns = h.frames.filter((f) => f[0] === FRAME.BUTTON || f[0] === FRAME.GESTURE).length;
  assert.equal(afterBtns, beforeBtns);
  assert.equal(lookUps, 1);
  assert.equal(switchers, 1);
});

test("three-finger swipe emits 4 cardinal directions; 4th finger freezes cleanly", () => {
  const dirs = [
    [0, -45, GESTURE_DIR.UP],
    [0, 45, GESTURE_DIR.DOWN],
    [-45, 0, GESTURE_DIR.LEFT],
    [45, 0, GESTURE_DIR.RIGHT],
  ];

  for (const [dx, dy, expected] of dirs) {
    const h = createHarness();
    h.engine.pointerDown(1, 100, 100);
    h.engine.pointerDown(2, 130, 100);
    h.engine.pointerDown(3, 160, 100);
    h.advance(16);
    h.engine.batchMove([
      { id: 1, x: 100 + dx, y: 100 + dy },
      { id: 2, x: 130 + dx, y: 100 + dy },
      { id: 3, x: 160 + dx, y: 100 + dy },
    ]);
    h.engine.pointerUp(1, 100 + dx, 100 + dy);
    h.engine.pointerUp(2, 130 + dx, 100 + dy);
    h.engine.pointerUp(3, 160 + dx, 100 + dy);

    const gFrames = h.frames.filter((f) => f[0] === FRAME.GESTURE).map((f) => Array.from(f));
    assert.deepEqual(gFrames, [[FRAME.GESTURE, 3, expected]]);
  }

  // 4-finger swipe must NOT emit any gesture frame
  const h4 = createHarness();
  h4.engine.pointerDown(1, 100, 100);
  h4.engine.pointerDown(2, 130, 100);
  h4.engine.pointerDown(3, 160, 100);
  h4.engine.pointerDown(4, 190, 100);
  h4.advance(16);
  h4.engine.batchMove([
    { id: 1, x: 100, y: 40 },
    { id: 2, x: 130, y: 40 },
    { id: 3, x: 160, y: 40 },
    { id: 4, x: 190, y: 40 },
  ]);
  h4.engine.pointerUp(1, 100, 40);
  h4.engine.pointerUp(2, 130, 40);
  h4.engine.pointerUp(3, 160, 40);
  h4.engine.pointerUp(4, 190, 40);

  const g4 = h4.frames.filter((f) => f[0] === FRAME.GESTURE);
  assert.equal(g4.length, 0);
});

test("transient 3-finger horizontal app switch scrubs every 38 dp and confirms on lift", () => {
  const events = [];
  const h = createHarness({
    shouldThreeFingerAppSwitch: (dir) =>
      dir === GESTURE_DIR.RIGHT ? true : dir === GESTURE_DIR.LEFT ? false : null,
    onThreeFingerAppSwitchStart: (fwd) => events.push(["start", fwd]),
    onThreeFingerAppSwitchStep: (fwd) => events.push(["step", fwd]),
    onThreeFingerAppSwitchEnd: (cancel) => events.push(["end", cancel]),
  });

  h.engine.pointerDown(1, 100, 100);
  h.engine.pointerDown(2, 130, 100);
  h.engine.pointerDown(3, 160, 100);
  h.advance(16);
  // Swipe right past 34 dp threshold -> starts forward
  h.engine.batchMove([
    { id: 1, x: 140, y: 100 },
    { id: 2, x: 170, y: 100 },
    { id: 3, x: 200, y: 100 },
  ]);
  h.advance(16);
  // Continue scrubbing right +40 dp -> step forward
  h.engine.batchMove([
    { id: 1, x: 180, y: 100 },
    { id: 2, x: 210, y: 100 },
    { id: 3, x: 240, y: 100 },
  ]);
  h.advance(16);
  // Scrub left -40 dp -> step backward
  h.engine.batchMove([
    { id: 1, x: 140, y: 100 },
    { id: 2, x: 170, y: 100 },
    { id: 3, x: 200, y: 100 },
  ]);
  // Lift first finger -> confirms (cancel = false)
  h.engine.pointerUp(1, 140, 100);
  h.engine.pointerUp(2, 170, 100);
  h.engine.pointerUp(3, 200, 100);

  assert.deepEqual(events, [
    ["start", true],
    ["step", true],
    ["step", false],
    ["end", false],
  ]);

  // Verify cancel() terminates transient switcher with cancel = true
  const events2 = [];
  const h2 = createHarness({
    shouldThreeFingerAppSwitch: (dir) => (dir === GESTURE_DIR.LEFT ? false : null),
    onThreeFingerAppSwitchStart: (fwd) => events2.push(["start", fwd]),
    onThreeFingerAppSwitchEnd: (cancel) => events2.push(["end", cancel]),
  });
  h2.engine.pointerDown(1, 200, 100);
  h2.engine.pointerDown(2, 230, 100);
  h2.engine.pointerDown(3, 260, 100);
  h2.advance(16);
  h2.engine.batchMove([
    { id: 1, x: 160, y: 100 },
    { id: 2, x: 190, y: 100 },
    { id: 3, x: 220, y: 100 },
  ]);
  h2.engine.cancel();
  assert.deepEqual(events2, [
    ["start", false],
    ["end", true],
  ]);
});

test("inline persistent app switcher: 1-finger scrub keeps open, 1-finger tap confirms, 2-finger tap cancels", () => {
  let active = true;
  const events = [];
  const h = createHarness({
    isAppSwitcherActive: () => active,
    onAppSwitcherStep: (fwd) => events.push(["step", fwd]),
    onAppSwitcherEnd: (cancel) => {
      events.push(["end", cancel]);
      active = false;
    },
  });

  // 1-finger horizontal scrub across 80 dp -> 2 steps forward, stays open on lift
  h.engine.pointerDown(1, 50, 100);
  h.advance(16);
  h.engine.pointerMove(1, 90, 100);
  h.advance(16);
  h.engine.pointerMove(1, 130, 100);
  h.advance(16);
  h.engine.pointerUp(1, 130, 100);
  assert.equal(active, true);
  assert.deepEqual(events, [
    ["step", true],
    ["step", true],
  ]);

  // 1-finger quick tap -> confirms (cancel = false)
  h.advance(50);
  h.engine.pointerDown(2, 100, 100);
  h.advance(60);
  h.engine.pointerUp(2, 101, 100);
  assert.equal(active, false);
  assert.deepEqual(events[events.length - 1], ["end", false]);

  // Re-open switcher and cancel via 2-finger quick tap
  active = true;
  events.length = 0;
  h.advance(50);
  h.engine.pointerDown(3, 100, 100);
  h.engine.pointerDown(4, 150, 100);
  h.advance(60);
  h.engine.pointerUp(3, 100, 100);
  h.engine.pointerUp(4, 150, 100);
  assert.equal(active, false);
  assert.deepEqual(events, [["end", true]]);
});

test("classifyRailSwipe thresholds and horizontal 1.15x bias", () => {
  assert.equal(classifyRailSwipe(20, 10), null);
  assert.equal(classifyRailSwipe(28, 0), GESTURE_DIR.RIGHT);
  assert.equal(classifyRailSwipe(-30, 5), GESTURE_DIR.LEFT);
  assert.equal(classifyRailSwipe(0, -22), GESTURE_DIR.UP);
  assert.equal(classifyRailSwipe(5, 25), GESTURE_DIR.DOWN);
  assert.equal(classifyRailSwipe(30, 25), GESTURE_DIR.RIGHT); // 30 >= 25 * 1.15 (28.75)
  assert.equal(classifyRailSwipe(28, 26), GESTURE_DIR.DOWN); // 28 < 26 * 1.15 (29.9)
});

test("PalmConn 3-state modifiers and interactive app switcher (macOS cmd & Windows alt)", () => {
  const OrigWS = globalThis.WebSocket;
  const sent = [];
  let activeSock = null;

  class MockWebSocket {
    static OPEN = 1;
    static CLOSED = 3;
    constructor(url) {
      this.url = url;
      this.readyState = MockWebSocket.OPEN;
      this.binaryType = "arraybuffer";
      this.onopen = null;
      this.onmessage = null;
      this.onerror = null;
      this.onclose = null;
      activeSock = this;
    }
    send(payload) {
      if (typeof payload === "string") sent.push(JSON.parse(payload));
    }
    close() {
      this.readyState = MockWebSocket.CLOSED;
    }
    emitMsg(obj) {
      this.onmessage?.({ data: JSON.stringify(obj) });
    }
  }

  globalThis.WebSocket = MockWebSocket;
  try {
    const conn = new wsMod.PalmConn();
    conn.connectTarget(parsePairUri("127.0.0.1:8787"));
    assert.ok(activeSock);
    activeSock.onopen?.();
    assert.equal(sent[0].type, "hello");
    assert.equal(sent[0].protocol, 2);
    assert.equal(sent[0].platform, "web");

    activeSock.emitMsg({
      type: "welcome",
      protocol: 2,
      server_id: "srv-mac",
      server_name: "MacBook",
      os: "macos",
      version: "2.2.3",
      trusted: true,
      paused: false,
      clipboard_enabled: true,
    });
    assert.equal(sent[1].type, "pair_request");

    activeSock.emitMsg({
      type: "pair_ok",
      cred: "cred-123",
      server_id: "srv-mac",
      server_name: "MacBook",
      file_token: "ft-123",
    });
    assert.equal(conn.isConnected, true);
    assert.equal(conn.state.fileToken, "ft-123");

    // 3-state modifiers: single tap -> sticky, quick 2nd tap -> locked, tap on locked -> off
    sent.length = 0;
    conn.tapModifier("cmd");
    assert.equal(conn.state.modifiers.cmd, "sticky");
    assert.deepEqual(sent[0], { type: "modifiers", cmd: true, alt: false, ctrl: false, shift: false });

    conn.tapModifier("cmd"); // within 340ms -> locked (active mask unchanged, no redundant modifiers frame)
    assert.equal(conn.state.modifiers.cmd, "locked");
    assert.equal(sent.length, 1);

    conn.tapModifier("shift");
    assert.equal(conn.state.modifiers.shift, "sticky");
    conn.clearStickyModifiers();
    assert.equal(conn.state.modifiers.cmd, "locked");
    assert.equal(conn.state.modifiers.shift, "off");

    conn.tapModifier("cmd"); // tap on locked -> off
    assert.equal(conn.state.modifiers.cmd, "off");

    // Interactive app switcher on macOS (holds cmd)
    sent.length = 0;
    conn.startAppSwitcher(true, true);
    assert.equal(conn.state.appSwitcherActive, true);
    conn.stepAppSwitcher(false);
    conn.endAppSwitcher(true);
    assert.equal(conn.state.appSwitcherActive, false);
    assert.deepEqual(sent, [
      { type: "key", key: "cmd", down: true },
      { type: "key_tap", key: "tab" },
      { type: "key_combo", keys: ["shift", "tab"] },
      { type: "key_tap", key: "esc" },
      { type: "key", key: "cmd", down: false },
    ]);

    // Transient app switcher does NOT set persistent appSwitcherActive=true
    sent.length = 0;
    conn.startAppSwitcher(true, false);
    assert.equal(conn.state.appSwitcherActive, false);
    conn.endAppSwitcher(false);
    assert.deepEqual(sent, [
      { type: "key", key: "cmd", down: true },
      { type: "key_tap", key: "tab" },
      { type: "key", key: "cmd", down: false },
    ]);

    conn.disconnect();
  } finally {
    globalThis.WebSocket = OrigWS;
  }
});
