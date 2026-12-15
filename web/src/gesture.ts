// Palm Protocol v2 touchpad gesture engine.
// Pure math + deterministic state machine matching Android `GestureEngine.kt` & `spec/gesture-vectors.json`.

import {
  BTN,
  BTN_ACTION,
  GESTURE_DIR,
  Q4_SCALE,
  ScrollPhase,
  buttonFrame,
  gestureFrame,
  moveFrame,
  pinchFrame,
  scrollFrame,
  toQ4,
} from "./proto";
import type { GestureDirValue } from "./proto";
import type { ThreeFingerTapAction } from "./settings";

export type TwoFingerIntent = "undecided" | "scroll" | "pinch";

export type HapticCue =
  | "tap"
  | "right_click"
  | "middle_click"
  | "drag_start"
  | "drag_end"
  | "pinch"
  | "three_finger";

export interface GestureOptions {
  sensitivity: number;
  scrollSpeed: number;
  accelerated: boolean;
  tapToClick: boolean;
  tapAndDrag: boolean;
  longPressDrag: boolean;
  longPressMs: number;
  pinchToZoom: boolean;
  threeFingerTap: ThreeFingerTapAction;
}

export interface VisualPointer {
  id: number;
  x: number;
  y: number;
}

export interface GestureCallbacks {
  sendBinary: (frame: Uint8Array) => void;
  onHaptic?: (cue: HapticCue) => void;
  onDragChanged?: (dragging: boolean) => void;
  onGestureHud?: (label: string) => void;
  onFirstTouch?: () => void;
  onSingleClickCompleted?: () => void;
  onThreeFingerLookUp?: () => void;
  onThreeFingerOpenSwitcher?: () => void;
  onThreeFingerSwipe?: (dir: GestureDirValue) => void;
  shouldThreeFingerOpenSwitcher?: (dir: GestureDirValue) => boolean;
  shouldThreeFingerAppSwitch?: (dir: GestureDirValue) => boolean | null;
  onThreeFingerAppSwitchStart?: (forward: boolean) => void;
  onThreeFingerAppSwitchStep?: (forward: boolean) => void;
  onThreeFingerAppSwitchEnd?: (cancel: boolean) => void;
  isAppSwitcherActive?: () => boolean;
  onAppSwitcherStep?: (forward: boolean) => void;
  onAppSwitcherEnd?: (cancel: boolean) => void;
  onVisualFrame?: (pointers: ReadonlyArray<VisualPointer>, dragging: boolean) => void;
  onInertiaStart?: () => void;
  nowMs?: () => number;
  setTimer?: (fn: () => void, ms: number) => number;
  clearTimer?: (id: number) => void;
}

// ---- Pure Gesture Math (verified against spec/gesture-vectors.json) ----

const SCROLL_START_DEAD_ZONE_DP = 7;
const SCROLL_PINCH_GUARD_DP = 13;
const PINCH_MIN_START_DIST_DP = 16;
const PINCH_MIN_DELTA_DP = 16;
const PINCH_MAX_START_DELTA_DP = 28;
const PINCH_RATIO_THRESH = 0.24;
const PINCH_MIN_PER_FINGER_DP = 4.5;
const PINCH_GUARD_PER_FINGER_DP = 3.0;
const PINCH_DOMINANCE_RATIO = 1.8;
const PINCH_MAX_COS_ANGLE = -0.25;
const PINCH_MIN_DENOM_DP = 48;

export const GestureMath = {
  SCROLL_START_DEAD_ZONE_DP,
  SCROLL_PINCH_GUARD_DP,
  PINCH_MIN_START_DIST_DP,
  PINCH_MIN_DELTA_DP,
  PINCH_MAX_START_DELTA_DP,
  PINCH_RATIO_THRESH,
  PINCH_MIN_PER_FINGER_DP,
  PINCH_GUARD_PER_FINGER_DP,
  PINCH_DOMINANCE_RATIO,
  PINCH_MAX_COS_ANGLE,
  PINCH_MIN_DENOM_DP,

  /**
   * Smoothstep pointer acceleration curve (exact match to `spec/gesture-vectors.json`).
   * t = clamp((v - 35) / 1065, 0, 1); smooth = t*t*(3 - 2*t); gain = sens * (0.90 + 3.30 * smooth)
   */
  accelGain(speedDpPerSec: number, sensitivity: number, accelerated: boolean): number {
    if (!accelerated) return sensitivity;
    const t = Math.max(0, Math.min(1, (speedDpPerSec - 35) / 1065));
    const smooth = t * t * (3 - 2 * t);
    return sensitivity * (0.9 + 3.3 * smooth);
  },

  /**
   * Soft dominant-axis lock for two-finger scrolling.
   */
  applyScrollAxisBias(dx: number, dy: number): [number, number] {
    const ax = Math.abs(dx);
    const ay = Math.abs(dy);
    if (ay > ax * 2.5 && ax < 1.8) return [dx * 0.15, dy];
    if (ax > ay * 2.5 && ay < 1.8) return [dx, dy * 0.15];
    return [dx, dy];
  },

  /**
   * Opposing-vector two-finger classifier: prevents false pinch triggers during uneven/splaying scroll.
   */
  classifyTwoFinger(
    startAX: number,
    startAY: number,
    startBX: number,
    startBY: number,
    curAX: number,
    curAY: number,
    curBX: number,
    curBY: number,
    pinchEnabled = true,
  ): TwoFingerIntent {
    const dax = curAX - startAX;
    const day = curAY - startAY;
    const dbx = curBX - startBX;
    const dby = curBY - startBY;

    const centerMove = Math.hypot((dax + dbx) * 0.5, (day + dby) * 0.5);
    if (!pinchEnabled) {
      return centerMove >= SCROLL_START_DEAD_ZONE_DP ? "scroll" : "undecided";
    }

    const r0x = startBX - startAX;
    const r0y = startBY - startAY;
    const startDist = Math.hypot(r0x, r0y);
    const rx = curBX - curAX;
    const ry = curBY - curAY;
    const curDist = Math.hypot(rx, ry);
    const distDelta = curDist - startDist;
    const absDistDelta = Math.abs(distDelta);

    let looksLikePinch = false;
    if (startDist >= PINCH_MIN_START_DIST_DP && absDistDelta > 0) {
      const midX = r0x + rx;
      const midY = r0y + ry;
      const midLen = Math.hypot(midX, midY);
      const ux = midLen > 1e-3 ? midX / midLen : r0x / startDist;
      const uy = midLen > 1e-3 ? midY / midLen : r0y / startDist;

      const radA = -(dax * ux + day * uy);
      const radB = dbx * ux + dby * uy;
      const pinchSign = distDelta >= 0 ? 1 : -1;
      const alignedA = radA * pinchSign;
      const alignedB = radB * pinchSign;

      const dot = dax * dbx + day * dby;
      const magA = Math.hypot(dax, day);
      const magB = Math.hypot(dbx, dby);
      const requiredDelta = Math.max(
        PINCH_MIN_DELTA_DP,
        Math.min(startDist * PINCH_RATIO_THRESH, PINCH_MAX_START_DELTA_DP),
      );

      if (
        absDistDelta >= requiredDelta &&
        alignedA >= PINCH_MIN_PER_FINGER_DP &&
        alignedB >= PINCH_MIN_PER_FINGER_DP &&
        magA > 0 &&
        magB > 0 &&
        dot <= PINCH_MAX_COS_ANGLE * magA * magB &&
        absDistDelta >= centerMove * PINCH_DOMINANCE_RATIO
      ) {
        return "pinch";
      }

      looksLikePinch =
        alignedA >= PINCH_GUARD_PER_FINGER_DP &&
        alignedB >= PINCH_GUARD_PER_FINGER_DP &&
        dot < 0 &&
        absDistDelta > centerMove * 1.4;
    }

    const scrollThresh = looksLikePinch ? SCROLL_PINCH_GUARD_DP : SCROLL_START_DEAD_ZONE_DP;
    return centerMove >= scrollThresh ? "scroll" : "undecided";
  },

  pinchDeltaPermille(prevDistDp: number, curDistDp: number): number {
    if (prevDistDp <= 4) return 0;
    const denom = Math.max(prevDistDp, PINCH_MIN_DENOM_DP);
    return ((curDistDp - prevDistDp) / denom) * 1000;
  },

  classifySwipeDirection(dxDp: number, dyDp: number, thresholdDp: number): GestureDirValue | null {
    if (Math.hypot(dxDp, dyDp) < thresholdDp) return null;
    if (Math.abs(dxDp) > Math.abs(dyDp)) {
      return dxDp > 0 ? GESTURE_DIR.RIGHT : GESTURE_DIR.LEFT;
    }
    return dyDp < 0 ? GESTURE_DIR.UP : GESTURE_DIR.DOWN;
  },
} as const;

/**
 * Classifies a swipe along the landscape bottom gesture rail.
 */
export function classifyRailSwipe(dx: number, dy: number): GestureDirValue | null {
  const ax = Math.abs(dx);
  const ay = Math.abs(dy);
  if (ax < 28 && ay < 22) return null;
  if (ax >= ay * 1.15) {
    return dx > 0 ? GESTURE_DIR.RIGHT : GESTURE_DIR.LEFT;
  }
  return dy < 0 ? GESTURE_DIR.UP : GESTURE_DIR.DOWN;
}

// ---- Gesture State Machine ----

type EngineState =
  | "idle"
  | "pending"
  | "move"
  | "drag"
  | "two_finger"
  | "three_finger"
  | "app_switcher"
  | "freeze";

interface Pt {
  x: number;
  y: number;
}

interface VelocitySample {
  tSec: number;
  x: number;
  y: number;
}

const DEAD_ZONE_DP = 3.2;
const TAP_MAX_SEC = 0.21;
const TWO_TAP_MAX_SEC = 0.23;
const TWO_TAP_DEAD_ZONE_DP = 9;
const THREE_TAP_MAX_SEC = 0.26;
const THREE_TAP_DEAD_ZONE_DP = 10;
const MULTI_TAP_WINDOW_SEC = 0.27;
const MULTI_TAP_RADIUS_DP = 18;
const THREE_FINGER_THRESH_DP = 34;
const APP_SWITCH_STEP_DP = 38;
const SWITCHER_TAP_MAX_SEC = 0.35;
const SWITCHER_TAP_DEAD_ZONE_DP = 10;
const SCROLL_BASE_GAIN = 1.65;
const INERTIA_DECAY_60HZ = 0.942;
const INERTIA_MIN_START_DP_PER_SEC = 85;
const INERTIA_STOP_DP_PER_SEC = 18;

export class GestureEngine {
  readonly options: GestureOptions = {
    sensitivity: 1.0,
    scrollSpeed: 1.0,
    accelerated: true,
    tapToClick: true,
    tapAndDrag: true,
    longPressDrag: true,
    longPressMs: 420,
    pinchToZoom: true,
    threeFingerTap: "look_up",
  };

  private readonly cb: GestureCallbacks;
  private readonly nowMsFn: () => number;
  private readonly setTimerFn: (fn: () => void, ms: number) => number;
  private readonly clearTimerFn: (id: number) => void;
  private extraInertiaStartHook: (() => void) | null = null;

  private state: EngineState = "idle";
  private readonly points = new Map<number, Pt>();
  private firstTouchNotified = false;

  // Single-finger state
  private mainId = -1;
  private mainAnchorX = 0;
  private mainAnchorY = 0;
  private downTimeSec = 0;
  private lastTapEndSec = -10;
  private lastTapX = 0;
  private lastTapY = 0;
  private tapStreak = 0;
  private tapDragCandidate = false;
  private longPressTimerId: number | null = null;

  // Sub-pixel move accumulators & smoothed velocity
  private moveRemX = 0;
  private moveRemY = 0;
  private smoothedSpeed = 0;
  private lastMoveMs = 0;

  // Two-finger scroll / pinch state
  private twoIds: number[] = [];
  private twoStartAX = 0;
  private twoStartAY = 0;
  private twoStartBX = 0;
  private twoStartBY = 0;
  private twoCenterX = 0;
  private twoCenterY = 0;
  private twoDistPrev = 0;
  private twoStartSec = 0;
  private twoTotalMoveDp = 0;
  private twoScrollStarted = false;
  private twoPinchLocked = false;
  private scrollAccX = 0;
  private scrollAccY = 0;
  private scrollRemX = 0;
  private scrollRemY = 0;
  private pinchAccPermille = 0;
  private readonly velocitySamples: VelocitySample[] = [];

  // Three-finger state
  private threeAnchorX = 0;
  private threeAnchorY = 0;
  private threePrevX = 0;
  private threePrevY = 0;
  private threeStartSec = 0;
  private threeTotalMoveDp = 0;
  private threeFired = false;
  private threeAppSwitchActive = false;
  private threeAppSwitchAccX = 0;

  // Inline persistent app-switcher state
  private switcherAccX = 0;
  private switcherMoved = false;
  private switcherMaxFingers = 0;
  private switcherTwoStartSec = 0;
  private switcherCentroidX = 0;
  private switcherCentroidY = 0;
  private switcherTotalMoveDp = 0;

  // Inertia state (dp/s)
  private inertiaActive = false;
  private inertiaVx = 0;
  private inertiaVy = 0;
  private inertiaRemX = 0;
  private inertiaRemY = 0;
  private inertiaLastMs = 0;

  constructor(callbacks: GestureCallbacks, initialOptions?: Partial<GestureOptions>) {
    this.cb = callbacks;
    this.nowMsFn =
      callbacks.nowMs ??
      (() => (typeof performance !== "undefined" ? performance.now() : Date.now()));
    this.setTimerFn =
      callbacks.setTimer ?? ((fn, ms) => globalThis.setTimeout(fn, ms) as unknown as number);
    this.clearTimerFn = callbacks.clearTimer ?? ((id) => globalThis.clearTimeout(id));
    if (initialOptions) {
      Object.assign(this.options, initialOptions);
    }
  }

  setOptions(partial: Partial<GestureOptions>): void {
    Object.assign(this.options, partial);
  }

  setInertiaStartHook(hook: (() => void) | null): void {
    this.extraInertiaStartHook = hook;
  }

  get isDragging(): boolean {
    return this.state === "drag";
  }

  get isInertiaActive(): boolean {
    return this.inertiaActive;
  }

  get lastTapStreak(): number {
    return this.tapStreak;
  }

  get activePointers(): VisualPointer[] {
    const out: VisualPointer[] = [];
    for (const [id, pt] of this.points) {
      out.push({ id, x: pt.x, y: pt.y });
    }
    return out;
  }

  private nowSec(): number {
    return this.nowMsFn() / 1000;
  }

  private appSwitcherActive(): boolean {
    return this.cb.isAppSwitcherActive?.() === true;
  }

  // ---- Public Pointer Entry Points ----

  pointerDown(id: number, x: number, y: number): void {
    if (!this.firstTouchNotified) {
      this.firstTouchNotified = true;
      this.cb.onFirstTouch?.();
    }
    this.points.set(id, { x, y });
    this.lastMoveMs = this.nowMsFn();
    this.onPointerDown(id);
    this.emitVisual();
  }

  pointerMove(id: number, x: number, y: number): void {
    this.batchMove([{ id, x, y }]);
  }

  batchMove(updates: ReadonlyArray<{ id: number; x: number; y: number }>): void {
    let mainDx = 0;
    let mainDy = 0;
    let hasMainDelta = false;
    for (let i = 0; i < updates.length; i++) {
      const u = updates[i];
      const p = this.points.get(u.id);
      if (!p) continue;
      const dx = u.x - p.x;
      const dy = u.y - p.y;
      p.x = u.x;
      p.y = u.y;
      if (u.id === this.mainId) {
        mainDx += dx;
        mainDy += dy;
        hasMainDelta = true;
      }
    }
    const nowMs = this.nowMsFn();
    const rawDt = (nowMs - this.lastMoveMs) / 1000;
    this.lastMoveMs = nowMs;
    const dtSec = rawDt >= 0.002 && rawDt <= 0.045 ? rawDt : 0.00833;
    this.onPointerMove(hasMainDelta, mainDx, mainDy, dtSec);
    this.emitVisual();
  }

  pointerUp(id: number, x: number, y: number): void {
    const released: Pt = { x, y };
    const prev = this.points.get(id);
    this.points.delete(id);
    if (prev && id === this.mainId && (this.state === "move" || this.state === "drag")) {
      const fdx = released.x - prev.x;
      const fdy = released.y - prev.y;
      if (Math.abs(fdx) > 0.05 || Math.abs(fdy) > 0.05) {
        const nowMs = this.nowMsFn();
        const rawDt = (nowMs - this.lastMoveMs) / 1000;
        const dtSec = rawDt >= 0.002 && rawDt <= 0.045 ? rawDt : 0.00833;
        this.emitMoveDelta(fdx, fdy, dtSec);
      }
    }
    this.onPointerUp(id, released, false);
    this.emitVisual();
  }

  cancel(): void {
    this.releaseAll();
  }

  releaseAll(): void {
    this.cancelLongPress();
    this.finishThreeFingerAppSwitch(true);
    this.cancelInertia(this.inertiaActive);
    if (this.state === "drag") {
      this.cb.sendBinary(buttonFrame(BTN.LEFT, BTN_ACTION.UP, 0));
      this.cb.onDragChanged?.(false);
    }
    if (this.state === "two_finger") {
      this.cancelActiveTwoFinger();
    }
    this.threeFired = false;
    this.points.clear();
    this.moveRemX = 0;
    this.moveRemY = 0;
    this.smoothedSpeed = 0;
    this.scrollAccX = 0;
    this.scrollAccY = 0;
    this.scrollRemX = 0;
    this.scrollRemY = 0;
    this.pinchAccPermille = 0;
    this.tapDragCandidate = false;
    this.state = "idle";
    this.emitVisual();
  }

  /**
   * Steps active scroll inertia forward to `nowMs` (defaults to engine clock).
   * Returns `true` if inertia is still active and needs another frame.
   */
  tickInertia(nowMs?: number): boolean {
    if (!this.inertiaActive) return false;
    const t = nowMs ?? this.nowMsFn();
    const rawDt = (t - this.inertiaLastMs) / 1000;
    const dtSec = Math.max(0.001, Math.min(0.05, rawDt));
    this.inertiaLastMs = t;

    const dx = this.inertiaVx * dtSec + this.inertiaRemX;
    const dy = this.inertiaVy * dtSec + this.inertiaRemY;
    const qx = toQ4(dx);
    const qy = toQ4(dy);
    if (qx !== 0 || qy !== 0) {
      this.cb.sendBinary(scrollFrame(ScrollPhase.MomentumChanged, qx, qy));
      this.inertiaRemX = dx - qx / Q4_SCALE;
      this.inertiaRemY = dy - qy / Q4_SCALE;
    } else {
      this.inertiaRemX = dx;
      this.inertiaRemY = dy;
    }

    const decay = Math.pow(INERTIA_DECAY_60HZ, dtSec * 60);
    this.inertiaVx *= decay;
    this.inertiaVy *= decay;

    if (Math.hypot(this.inertiaVx, this.inertiaVy) < INERTIA_STOP_DP_PER_SEC) {
      this.inertiaActive = false;
      this.cb.sendBinary(scrollFrame(ScrollPhase.MomentumEnd, 0, 0));
      return false;
    }
    return true;
  }

  // ---- Internal Transitions ----

  private onPointerDown(pointerId: number): void {
    // Touching down ALWAYS cancels running scroll inertia immediately.
    if (this.inertiaActive) {
      this.cancelInertia(true);
    }

    const count = this.points.size;
    const now = this.nowSec();

    switch (this.state) {
      case "idle": {
        if (this.appSwitcherActive()) {
          const pt = this.points.get(pointerId);
          if (!pt) return;
          this.state = "app_switcher";
          this.mainId = pointerId;
          this.mainAnchorX = pt.x;
          this.mainAnchorY = pt.y;
          this.downTimeSec = now;
          this.switcherAccX = 0;
          this.switcherMoved = false;
          this.switcherMaxFingers = count;
          this.switcherTwoStartSec = now;
          this.switcherCentroidX = pt.x;
          this.switcherCentroidY = pt.y;
          this.switcherTotalMoveDp = 0;
          if (count >= 4) {
            this.state = "freeze";
          } else if (count === 3) {
            this.enterThreeFinger();
          }
          return;
        }
        if (count >= 4) {
          this.state = "freeze";
          return;
        }
        const pt = this.points.get(pointerId);
        if (!pt) return;
        this.state = "pending";
        this.mainId = pointerId;
        this.mainAnchorX = pt.x;
        this.mainAnchorY = pt.y;
        this.downTimeSec = now;
        this.moveRemX = 0;
        this.moveRemY = 0;
        this.smoothedSpeed = 0;

        const withinWindow =
          now - this.lastTapEndSec <= MULTI_TAP_WINDOW_SEC &&
          Math.hypot(pt.x - this.lastTapX, pt.y - this.lastTapY) <= MULTI_TAP_RADIUS_DP;
        this.tapDragCandidate = withinWindow && this.options.tapToClick && this.options.tapAndDrag;
        if (!withinWindow) {
          this.tapStreak = 0;
        }
        if (this.options.longPressDrag && !this.tapDragCandidate) {
          this.scheduleLongPress();
        }
        break;
      }

      case "pending":
      case "move": {
        this.cancelLongPress();
        if (count >= 4) {
          this.tapDragCandidate = false;
          this.state = "freeze";
        } else if (count === 3) {
          this.enterThreeFinger();
        } else if (count === 2) {
          this.enterTwoFinger();
        }
        break;
      }

      case "two_finger": {
        if (count >= 4) {
          this.cancelActiveTwoFinger();
          this.state = "freeze";
        } else if (count === 3) {
          this.cancelActiveTwoFinger();
          this.enterThreeFinger();
        } else if (
          count === 2 &&
          !this.twoScrollStarted &&
          !this.twoPinchLocked &&
          (this.twoIds.length < 2 ||
            !this.points.has(this.twoIds[0]) ||
            !this.points.has(this.twoIds[1]))
        ) {
          this.enterTwoFinger();
        }
        break;
      }

      case "three_finger": {
        if (count >= 4) {
          this.finishThreeFingerAppSwitch(false);
          this.state = "freeze";
        }
        break;
      }

      case "app_switcher": {
        if (!this.appSwitcherActive()) {
          this.state = count === 0 ? "idle" : "freeze";
        } else {
          if (count > this.switcherMaxFingers) this.switcherMaxFingers = count;
          if (count >= 4) {
            this.state = "freeze";
          } else if (count === 3 && !this.switcherMoved) {
            this.enterThreeFinger();
          } else if (count === 2) {
            this.switcherTwoStartSec = now;
            const c = this.centroid();
            this.switcherCentroidX = c.x;
            this.switcherCentroidY = c.y;
          }
        }
        break;
      }

      case "drag":
      case "freeze":
        break;
    }
  }

  private onPointerMove(hasMainDelta: boolean, dxDp: number, dyDp: number, dtSec: number): void {
    switch (this.state) {
      case "pending": {
        const p = this.points.get(this.mainId);
        if (!p) return;
        const dist = Math.hypot(p.x - this.mainAnchorX, p.y - this.mainAnchorY);
        if (dist > DEAD_ZONE_DP) {
          this.cancelLongPress();
          this.smoothedSpeed = 0;
          if (this.tapDragCandidate) {
            this.tapDragCandidate = false;
            this.state = "drag";
            this.cb.sendBinary(buttonFrame(BTN.LEFT, BTN_ACTION.DOWN, 0));
            this.cb.onHaptic?.("drag_start");
            this.cb.onDragChanged?.(true);
            this.cb.onGestureHud?.("拖拽中");
          } else {
            this.state = "move";
          }
          const bx = (p.x - this.mainAnchorX) * 0.5;
          const by = (p.y - this.mainAnchorY) * 0.5;
          const initDx = hasMainDelta && Math.abs(dxDp) > Math.abs(bx) ? dxDp : bx;
          const initDy = hasMainDelta && Math.abs(dyDp) > Math.abs(by) ? dyDp : by;
          this.emitMoveDelta(initDx, initDy, dtSec);
        }
        // Emit ZERO motion inside dead zone to suppress click drift.
        break;
      }

      case "move":
      case "drag": {
        if (hasMainDelta) {
          this.emitMoveDelta(dxDp, dyDp, dtSec);
        }
        break;
      }

      case "two_finger": {
        this.updateTwoFinger();
        this.flushPendingTwoFinger();
        break;
      }

      case "three_finger": {
        this.updateThreeFinger();
        break;
      }

      case "app_switcher": {
        this.updateAppSwitcher(hasMainDelta, dxDp, dyDp);
        break;
      }

      case "idle":
      case "freeze":
        break;
    }
  }

  private onPointerUp(pointerId: number, released: Pt, cancelled: boolean): void {
    const now = this.nowSec();

    switch (this.state) {
      case "pending": {
        this.cancelLongPress();
        const dt = now - this.downTimeSec;
        const target = pointerId === this.mainId ? released : (this.points.get(this.mainId) ?? released);
        const moved = Math.hypot(target.x - this.mainAnchorX, target.y - this.mainAnchorY);
        if (!cancelled && this.options.tapToClick && dt <= TAP_MAX_SEC && moved <= DEAD_ZONE_DP) {
          const withinChain =
            now - this.lastTapEndSec <= MULTI_TAP_WINDOW_SEC &&
            Math.hypot(target.x - this.lastTapX, target.y - this.lastTapY) <= MULTI_TAP_RADIUS_DP;
          this.tapStreak = withinChain ? Math.min(3, this.tapStreak + 1) : 1;
          this.lastTapEndSec = now;
          this.lastTapX = target.x;
          this.lastTapY = target.y;
          // count=0 lets host compute native clickState 1/2/3 without waiting or duplicate clicks.
          this.cb.sendBinary(buttonFrame(BTN.LEFT, BTN_ACTION.CLICK, 0));
          this.cb.onHaptic?.("tap");
          this.cb.onSingleClickCompleted?.();
        } else {
          this.tapStreak = 0;
        }
        this.tapDragCandidate = false;
        this.state = this.points.size === 0 ? "idle" : "freeze";
        break;
      }

      case "move": {
        if (this.points.size === 0) {
          this.state = "idle";
        } else if (pointerId === this.mainId) {
          const next = this.points.keys().next();
          if (!next.done) this.mainId = next.value;
        }
        break;
      }

      case "drag": {
        if (this.points.size === 0) {
          this.cb.sendBinary(buttonFrame(BTN.LEFT, BTN_ACTION.UP, 0));
          this.cb.onHaptic?.("drag_end");
          this.cb.onDragChanged?.(false);
          this.state = "idle";
        } else if (pointerId === this.mainId) {
          const next = this.points.keys().next();
          if (!next.done) this.mainId = next.value;
        }
        break;
      }

      case "two_finger": {
        const wasRightTap =
          !cancelled &&
          !this.twoScrollStarted &&
          !this.twoPinchLocked &&
          now - this.twoStartSec <= TWO_TAP_MAX_SEC &&
          this.twoTotalMoveDp <= TWO_TAP_DEAD_ZONE_DP;

        if (this.points.size === 0) {
          if (wasRightTap) {
            this.cb.sendBinary(scrollFrame(ScrollPhase.Cancelled, 0, 0));
            this.cb.sendBinary(buttonFrame(BTN.RIGHT, BTN_ACTION.CLICK, 1));
            this.cb.onHaptic?.("right_click");
            this.cb.onSingleClickCompleted?.();
          } else if (this.twoPinchLocked) {
            this.cb.sendBinary(pinchFrame(ScrollPhase.Ended, 0));
          } else if (this.twoScrollStarted) {
            this.cb.sendBinary(scrollFrame(ScrollPhase.Ended, 0, 0));
            if (!cancelled) this.startInertia();
          } else {
            this.cb.sendBinary(scrollFrame(ScrollPhase.Cancelled, 0, 0));
          }
          this.state = "idle";
        } else {
          if (this.twoPinchLocked) {
            this.cb.sendBinary(pinchFrame(ScrollPhase.Ended, 0));
            this.state = "freeze";
          } else if (this.twoScrollStarted) {
            this.cb.sendBinary(scrollFrame(ScrollPhase.Ended, 0, 0));
            if (!cancelled) this.startInertia();
            this.state = "freeze";
          }
        }
        break;
      }

      case "three_finger": {
        if (this.threeAppSwitchActive) {
          this.finishThreeFingerAppSwitch(cancelled);
          this.state = this.points.size === 0 ? "idle" : "freeze";
        } else if (this.points.size === 0) {
          const wasThreeTap =
            !cancelled &&
            !this.threeFired &&
            now - this.threeStartSec <= THREE_TAP_MAX_SEC &&
            this.threeTotalMoveDp <= THREE_TAP_DEAD_ZONE_DP;
          if (wasThreeTap) {
            switch (this.options.threeFingerTap) {
              case "look_up":
                if (!this.appSwitcherActive()) {
                  this.cb.onHaptic?.("tap");
                  this.cb.onThreeFingerLookUp?.();
                }
                break;
              case "middle_click":
                if (!this.appSwitcherActive()) {
                  this.cb.sendBinary(buttonFrame(BTN.MIDDLE, BTN_ACTION.CLICK, 1));
                  this.cb.onHaptic?.("middle_click");
                  this.cb.onGestureHud?.("中键点击");
                  this.cb.onSingleClickCompleted?.();
                }
                break;
              case "app_switcher":
                this.cb.onHaptic?.("three_finger");
                this.cb.onThreeFingerOpenSwitcher?.();
                break;
              case "off":
                break;
            }
          }
          this.state = "idle";
        } else if (this.threeFired) {
          this.state = "freeze";
        }
        break;
      }

      case "app_switcher": {
        if (!this.appSwitcherActive()) {
          this.state = this.points.size === 0 ? "idle" : "freeze";
        } else if (this.points.size === 0) {
          if (!cancelled && !this.switcherMoved) {
            const target = pointerId === this.mainId ? released : (this.points.get(this.mainId) ?? released);
            if (this.switcherMaxFingers === 1) {
              const dt = now - this.downTimeSec;
              const moved = Math.hypot(target.x - this.mainAnchorX, target.y - this.mainAnchorY);
              if (dt <= SWITCHER_TAP_MAX_SEC && moved <= SWITCHER_TAP_DEAD_ZONE_DP) {
                this.cb.onHaptic?.("tap");
                this.cb.onAppSwitcherEnd?.(false);
              }
            } else if (this.switcherMaxFingers === 2) {
              const dt = now - this.switcherTwoStartSec;
              if (dt <= TWO_TAP_MAX_SEC && this.switcherTotalMoveDp <= SWITCHER_TAP_DEAD_ZONE_DP) {
                this.cb.onHaptic?.("right_click");
                this.cb.onAppSwitcherEnd?.(true);
              }
            }
          }
          this.state = "idle";
        } else if (pointerId === this.mainId) {
          const next = this.points.keys().next();
          if (!next.done) this.mainId = next.value;
        }
        break;
      }

      case "freeze": {
        if (this.points.size === 0) {
          this.state = "idle";
        }
        break;
      }

      case "idle":
        break;
    }
  }

  private centroid(): Pt {
    let sx = 0;
    let sy = 0;
    const n = this.points.size || 1;
    for (const p of this.points.values()) {
      sx += p.x;
      sy += p.y;
    }
    return { x: sx / n, y: sy / n };
  }

  private enterTwoFinger(): void {
    this.state = "two_finger";
    this.tapDragCandidate = false;
    this.smoothedSpeed = 0;
    this.scrollAccX = 0;
    this.scrollAccY = 0;
    this.scrollRemX = 0;
    this.scrollRemY = 0;
    this.pinchAccPermille = 0;
    this.twoScrollStarted = false;
    this.twoPinchLocked = false;
    this.twoTotalMoveDp = 0;

    const iter = this.points.entries();
    const first = iter.next().value;
    const second = iter.next().value;
    if (!first || !second) return;
    this.twoIds = [first[0], second[0]];
    const a = first[1];
    const b = second[1];
    this.twoStartAX = a.x;
    this.twoStartAY = a.y;
    this.twoStartBX = b.x;
    this.twoStartBY = b.y;
    this.twoCenterX = (a.x + b.x) * 0.5;
    this.twoCenterY = (a.y + b.y) * 0.5;
    this.twoDistPrev = Math.hypot(a.x - b.x, a.y - b.y);
    this.twoStartSec = this.nowSec();
    this.velocitySamples.length = 0;
    this.velocitySamples.push({ tSec: this.twoStartSec, x: this.twoCenterX, y: this.twoCenterY });
    this.cb.sendBinary(scrollFrame(ScrollPhase.MayBegin, 0, 0));
  }

  private cancelActiveTwoFinger(): void {
    if (this.twoPinchLocked) {
      this.cb.sendBinary(pinchFrame(ScrollPhase.Cancelled, 0));
    } else {
      this.cb.sendBinary(scrollFrame(ScrollPhase.Cancelled, 0, 0));
    }
  }

  private updateTwoFinger(): void {
    if (this.twoIds.length < 2) return;
    const a = this.points.get(this.twoIds[0]);
    const b = this.points.get(this.twoIds[1]);
    if (!a || !b) return;

    const cx = (a.x + b.x) * 0.5;
    const cy = (a.y + b.y) * 0.5;
    const dist = Math.hypot(a.x - b.x, a.y - b.y);
    const dx = cx - this.twoCenterX;
    const dy = cy - this.twoCenterY;
    this.twoTotalMoveDp += Math.hypot(dx, dy);

    if (!this.twoPinchLocked && !this.twoScrollStarted) {
      const intent = GestureMath.classifyTwoFinger(
        this.twoStartAX,
        this.twoStartAY,
        this.twoStartBX,
        this.twoStartBY,
        a.x,
        a.y,
        b.x,
        b.y,
        this.options.pinchToZoom,
      );
      if (intent === "pinch") {
        this.twoPinchLocked = true;
        this.cb.sendBinary(scrollFrame(ScrollPhase.Cancelled, 0, 0));
        this.cb.sendBinary(pinchFrame(ScrollPhase.Began, 0));
        this.cb.onHaptic?.("pinch");
        this.cb.onGestureHud?.("双指缩放");
      } else if (intent === "scroll") {
        this.twoScrollStarted = true;
        this.cb.sendBinary(scrollFrame(ScrollPhase.Began, 0, 0));
      }
    }

    if (this.twoPinchLocked) {
      this.pinchAccPermille += GestureMath.pinchDeltaPermille(this.twoDistPrev, dist);
    } else if (this.twoScrollStarted) {
      const [bx, by] = GestureMath.applyScrollAxisBias(dx, dy);
      this.scrollAccX += bx;
      this.scrollAccY += by;
    }

    this.twoCenterX = cx;
    this.twoCenterY = cy;
    this.twoDistPrev = dist;

    const now = this.nowSec();
    this.velocitySamples.push({ tSec: now, x: cx, y: cy });
    while (this.velocitySamples.length > 2 && now - this.velocitySamples[0].tSec > 0.09) {
      this.velocitySamples.shift();
    }
  }

  private enterThreeFinger(): void {
    this.state = "three_finger";
    this.threeFired = false;
    this.threeAppSwitchActive = false;
    this.threeAppSwitchAccX = 0;
    this.threeTotalMoveDp = 0;
    this.threeStartSec = this.nowSec();
    const c = this.centroid();
    this.threeAnchorX = c.x;
    this.threeAnchorY = c.y;
    this.threePrevX = c.x;
    this.threePrevY = c.y;
  }

  private updateThreeFinger(): void {
    if (this.points.size !== 3) return;
    const c = this.centroid();
    const stepDx = c.x - this.threePrevX;
    const stepDy = c.y - this.threePrevY;
    this.threePrevX = c.x;
    this.threePrevY = c.y;
    this.threeTotalMoveDp += Math.hypot(stepDx, stepDy);

    if (this.threeAppSwitchActive) {
      this.threeAppSwitchAccX += stepDx;
      while (this.threeAppSwitchAccX >= APP_SWITCH_STEP_DP) {
        this.threeAppSwitchAccX -= APP_SWITCH_STEP_DP;
        this.cb.onHaptic?.("tap");
        this.cb.onThreeFingerAppSwitchStep?.(true);
      }
      while (this.threeAppSwitchAccX <= -APP_SWITCH_STEP_DP) {
        this.threeAppSwitchAccX += APP_SWITCH_STEP_DP;
        this.cb.onHaptic?.("tap");
        this.cb.onThreeFingerAppSwitchStep?.(false);
      }
      return;
    }

    if (this.threeFired) return;
    const dx = c.x - this.threeAnchorX;
    const dy = c.y - this.threeAnchorY;
    const dir = GestureMath.classifySwipeDirection(dx, dy, THREE_FINGER_THRESH_DP);
    if (dir === null) return;
    this.threeFired = true;

    if (this.cb.shouldThreeFingerOpenSwitcher?.(dir) === true) {
      this.cb.onHaptic?.("three_finger");
      this.cb.onThreeFingerOpenSwitcher?.();
      return;
    }

    const appSwitchForward =
      dir === GESTURE_DIR.LEFT || dir === GESTURE_DIR.RIGHT
        ? (this.cb.shouldThreeFingerAppSwitch?.(dir) ?? null)
        : null;
    if (appSwitchForward !== null) {
      this.threeAppSwitchActive = true;
      this.threeAppSwitchAccX = 0;
      this.cb.onHaptic?.("three_finger");
      this.cb.onThreeFingerAppSwitchStart?.(appSwitchForward);
      this.cb.onGestureHud?.("切换应用");
      return;
    }

    if (this.appSwitcherActive()) {
      this.cb.onAppSwitcherEnd?.(true);
    }

    this.cb.sendBinary(gestureFrame(3, dir));
    this.cb.onHaptic?.("three_finger");
    if (this.cb.onThreeFingerSwipe) {
      this.cb.onThreeFingerSwipe(dir);
    } else {
      const label =
        dir === GESTURE_DIR.RIGHT
          ? "三指右滑"
          : dir === GESTURE_DIR.LEFT
            ? "三指左滑"
            : dir === GESTURE_DIR.UP
              ? "三指上滑"
              : "三指下滑";
      this.cb.onGestureHud?.(label);
    }
  }

  private finishThreeFingerAppSwitch(cancel: boolean): void {
    if (!this.threeAppSwitchActive) return;
    this.threeAppSwitchActive = false;
    this.threeAppSwitchAccX = 0;
    this.cb.onThreeFingerAppSwitchEnd?.(cancel);
  }

  private updateAppSwitcher(hasMainDelta: boolean, dxDp: number, dyDp: number): void {
    if (!this.appSwitcherActive()) {
      this.state = this.points.size === 0 ? "idle" : "freeze";
      return;
    }
    if (this.points.size === 1 && hasMainDelta) {
      const p = this.points.get(this.mainId);
      if (!p) return;
      const dist = Math.hypot(p.x - this.mainAnchorX, p.y - this.mainAnchorY);
      if (dist > SWITCHER_TAP_DEAD_ZONE_DP) {
        this.switcherMoved = true;
      }
      this.switcherTotalMoveDp += Math.hypot(dxDp, dyDp);
      this.switcherAccX += dxDp;
      while (this.switcherAccX >= APP_SWITCH_STEP_DP) {
        this.switcherAccX -= APP_SWITCH_STEP_DP;
        this.switcherMoved = true;
        this.cb.onHaptic?.("tap");
        this.cb.onAppSwitcherStep?.(true);
      }
      while (this.switcherAccX <= -APP_SWITCH_STEP_DP) {
        this.switcherAccX += APP_SWITCH_STEP_DP;
        this.switcherMoved = true;
        this.cb.onHaptic?.("tap");
        this.cb.onAppSwitcherStep?.(false);
      }
    } else if (this.points.size === 2) {
      const c = this.centroid();
      this.switcherTotalMoveDp += Math.hypot(c.x - this.switcherCentroidX, c.y - this.switcherCentroidY);
      this.switcherCentroidX = c.x;
      this.switcherCentroidY = c.y;
      if (this.switcherTotalMoveDp > SWITCHER_TAP_DEAD_ZONE_DP) {
        this.switcherMoved = true;
      }
    }
  }

  private scheduleLongPress(): void {
    this.cancelLongPress();
    const delayMs = Math.max(250, Math.min(750, Math.round(this.options.longPressMs)));
    this.longPressTimerId = this.setTimerFn(() => {
      this.longPressTimerId = null;
      if (this.state === "pending" && this.points.size === 1) {
        this.state = "drag";
        this.cb.sendBinary(buttonFrame(BTN.LEFT, BTN_ACTION.DOWN, 0));
        this.cb.onHaptic?.("drag_start");
        this.cb.onDragChanged?.(true);
        this.cb.onGestureHud?.("拖拽中");
        this.emitVisual();
      }
    }, delayMs);
  }

  private cancelLongPress(): void {
    if (this.longPressTimerId !== null) {
      this.clearTimerFn(this.longPressTimerId);
      this.longPressTimerId = null;
    }
  }

  private emitMoveDelta(dxDp: number, dyDp: number, dtSec: number): void {
    if (dxDp === 0 && dyDp === 0) return;
    const dist = Math.hypot(dxDp, dyDp);
    const instSpeed = dist / dtSec;
    if (this.smoothedSpeed <= 0) {
      this.smoothedSpeed = instSpeed;
    } else if (instSpeed > this.smoothedSpeed) {
      this.smoothedSpeed = this.smoothedSpeed * 0.28 + instSpeed * 0.72;
    } else {
      this.smoothedSpeed = this.smoothedSpeed * 0.45 + instSpeed * 0.55;
    }

    const gain = GestureMath.accelGain(
      this.smoothedSpeed,
      this.options.sensitivity,
      this.options.accelerated,
    );
    const scaledX = dxDp * gain + this.moveRemX;
    const scaledY = dyDp * gain + this.moveRemY;

    const qx = toQ4(scaledX);
    const qy = toQ4(scaledY);
    if (qx !== 0 || qy !== 0) {
      this.cb.sendBinary(moveFrame(qx, qy));
      this.moveRemX = scaledX - qx / Q4_SCALE;
      this.moveRemY = scaledY - qy / Q4_SCALE;
    } else {
      this.moveRemX = scaledX;
      this.moveRemY = scaledY;
    }
  }

  private flushPendingTwoFinger(): void {
    if (this.twoPinchLocked) {
      const pInt = Math.trunc(this.pinchAccPermille);
      if (pInt !== 0) {
        this.cb.sendBinary(pinchFrame(ScrollPhase.Changed, pInt));
        this.pinchAccPermille -= pInt;
      }
    } else if (this.twoScrollStarted) {
      if (this.scrollAccX === 0 && this.scrollAccY === 0) return;
      const scale = this.options.scrollSpeed * SCROLL_BASE_GAIN;
      const sx = this.scrollAccX * scale + this.scrollRemX;
      const sy = this.scrollAccY * scale + this.scrollRemY;
      this.scrollAccX = 0;
      this.scrollAccY = 0;

      const qx = toQ4(sx);
      const qy = toQ4(sy);
      if (qx !== 0 || qy !== 0) {
        this.cb.sendBinary(scrollFrame(ScrollPhase.Changed, qx, qy));
        this.scrollRemX = sx - qx / Q4_SCALE;
        this.scrollRemY = sy - qy / Q4_SCALE;
      } else {
        this.scrollRemX = sx;
        this.scrollRemY = sy;
      }
    }
  }

  private startInertia(): void {
    if (this.velocitySamples.length < 2) return;
    const first = this.velocitySamples[0];
    const last = this.velocitySamples[this.velocitySamples.length - 1];
    const dtSec = last.tSec - first.tSec;
    if (dtSec < 0.006) return;

    const scale = this.options.scrollSpeed * SCROLL_BASE_GAIN;
    const rawVx = ((last.x - first.x) / dtSec) * scale;
    const rawVy = ((last.y - first.y) / dtSec) * scale;
    const [vx, vy] = GestureMath.applyScrollAxisBias(rawVx, rawVy);
    if (Math.hypot(vx, vy) < INERTIA_MIN_START_DP_PER_SEC) return;

    this.inertiaVx = vx;
    this.inertiaVy = vy;
    this.inertiaRemX = 0;
    this.inertiaRemY = 0;
    this.inertiaActive = true;
    this.inertiaLastMs = this.nowMsFn();
    this.cb.sendBinary(scrollFrame(ScrollPhase.MomentumBegin, 0, 0));
    this.cb.onInertiaStart?.();
    this.extraInertiaStartHook?.();
  }

  private cancelInertia(sendCancelFrame: boolean): void {
    if (!this.inertiaActive) return;
    this.inertiaActive = false;
    this.inertiaVx = 0;
    this.inertiaVy = 0;
    if (sendCancelFrame) {
      this.cb.sendBinary(scrollFrame(ScrollPhase.Cancelled, 0, 0));
    }
  }

  private emitVisual(): void {
    if (!this.cb.onVisualFrame) return;
    this.cb.onVisualFrame(this.activePointers, this.state === "drag");
  }
}

// ---- DOM Pointer Adapter (zero leaked listeners, rAF coalescing + inertia ticking) ----

export interface TouchpadHandle {
  destroy: () => void;
  startInertiaLoop: () => void;
}

export function attachTouchpad(
  el: HTMLElement,
  engine: GestureEngine,
  onPointersChange?: (pointers: ReadonlyArray<VisualPointer>, dragging: boolean) => void,
): TouchpadHandle {
  const pendingMoves = new Map<number, { x: number; y: number }>();
  let moveRafId = 0;
  let inertiaRafId = 0;
  let destroyed = false;

  const toLocal = (e: PointerEvent): { x: number; y: number } => {
    const rect = el.getBoundingClientRect();
    return { x: e.clientX - rect.left, y: e.clientY - rect.top };
  };

  const notifyPointers = (): void => {
    onPointersChange?.(engine.activePointers, engine.isDragging);
  };

  const flushPendingMoves = (): void => {
    if (moveRafId !== 0) {
      cancelAnimationFrame(moveRafId);
      moveRafId = 0;
    }
    if (pendingMoves.size === 0) return;
    const batch: Array<{ id: number; x: number; y: number }> = [];
    for (const [id, pt] of pendingMoves) {
      batch.push({ id, x: pt.x, y: pt.y });
    }
    pendingMoves.clear();
    engine.batchMove(batch);
    notifyPointers();
  };

  const scheduleMoveFlush = (): void => {
    if (moveRafId !== 0 || destroyed) return;
    moveRafId = requestAnimationFrame(() => {
      moveRafId = 0;
      if (destroyed) return;
      flushPendingMoves();
    });
  };

  const inertiaStep = (ts: number): void => {
    inertiaRafId = 0;
    if (destroyed) return;
    if (engine.tickInertia(ts)) {
      inertiaRafId = requestAnimationFrame(inertiaStep);
    }
  };

  const startInertiaLoop = (): void => {
    if (destroyed || inertiaRafId !== 0 || !engine.isInertiaActive) return;
    inertiaRafId = requestAnimationFrame(inertiaStep);
  };

  engine.setInertiaStartHook(startInertiaLoop);

  const onPointerDown = (e: PointerEvent): void => {
    if (e.pointerType === "mouse" && e.button !== 0) return;
    e.preventDefault();
    flushPendingMoves();
    try {
      el.setPointerCapture(e.pointerId);
    } catch {
      // ignore if browser disallows capture
    }
    const pt = toLocal(e);
    engine.pointerDown(e.pointerId, pt.x, pt.y);
    notifyPointers();
  };

  const onPointerMove = (e: PointerEvent): void => {
    if (e.pointerType === "mouse" && e.buttons === 0) return;
    e.preventDefault();
    const coalesced =
      typeof e.getCoalescedEvents === "function" ? e.getCoalescedEvents() : null;
    const list = coalesced && coalesced.length > 0 ? coalesced : [e];
    const rect = el.getBoundingClientRect();
    const last = list[list.length - 1];
    pendingMoves.set(e.pointerId, {
      x: last.clientX - rect.left,
      y: last.clientY - rect.top,
    });
    scheduleMoveFlush();
  };

  const onPointerUp = (e: PointerEvent): void => {
    e.preventDefault();
    flushPendingMoves();
    try {
      if (el.hasPointerCapture(e.pointerId)) {
        el.releasePointerCapture(e.pointerId);
      }
    } catch {
      // ignore
    }
    const pt = toLocal(e);
    engine.pointerUp(e.pointerId, pt.x, pt.y);
    if (engine.isInertiaActive) {
      startInertiaLoop();
    }
    notifyPointers();
  };

  const onPointerCancel = (e: PointerEvent): void => {
    e.preventDefault();
    pendingMoves.clear();
    if (moveRafId !== 0) {
      cancelAnimationFrame(moveRafId);
      moveRafId = 0;
    }
    engine.cancel();
    notifyPointers();
  };

  const onPreventDefault = (e: Event): void => {
    e.preventDefault();
  };

  const nonPassive: AddEventListenerOptions = { passive: false };

  el.addEventListener("pointerdown", onPointerDown, nonPassive);
  el.addEventListener("pointermove", onPointerMove, nonPassive);
  el.addEventListener("pointerup", onPointerUp, nonPassive);
  el.addEventListener("pointercancel", onPointerCancel, nonPassive);
  el.addEventListener("touchstart", onPreventDefault, nonPassive);
  el.addEventListener("touchmove", onPreventDefault, nonPassive);
  el.addEventListener("touchend", onPreventDefault, nonPassive);
  el.addEventListener("gesturestart", onPreventDefault, nonPassive);
  el.addEventListener("gesturechange", onPreventDefault, nonPassive);
  el.addEventListener("contextmenu", onPreventDefault);

  return {
    startInertiaLoop,
    destroy: () => {
      destroyed = true;
      engine.setInertiaStartHook(null);
      if (moveRafId !== 0) {
        cancelAnimationFrame(moveRafId);
        moveRafId = 0;
      }
      if (inertiaRafId !== 0) {
        cancelAnimationFrame(inertiaRafId);
        inertiaRafId = 0;
      }
      pendingMoves.clear();
      el.removeEventListener("pointerdown", onPointerDown, nonPassive);
      el.removeEventListener("pointermove", onPointerMove, nonPassive);
      el.removeEventListener("pointerup", onPointerUp, nonPassive);
      el.removeEventListener("pointercancel", onPointerCancel, nonPassive);
      el.removeEventListener("touchstart", onPreventDefault, nonPassive);
      el.removeEventListener("touchmove", onPreventDefault, nonPassive);
      el.removeEventListener("touchend", onPreventDefault, nonPassive);
      el.removeEventListener("gesturestart", onPreventDefault, nonPassive);
      el.removeEventListener("gesturechange", onPreventDefault, nonPassive);
      el.removeEventListener("contextmenu", onPreventDefault);
    },
  };
}
