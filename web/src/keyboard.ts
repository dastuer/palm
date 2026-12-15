// Palm Web PWA v2 visible docked IME input overlay.
// Tracks window.visualViewport so the bar stays docked directly above the mobile soft keyboard.

import type { ModKey, ModifierBarState } from "./proto";
import type { ConnSnapshot, PalmConn } from "./ws";

const SENTINEL = "\u200B";
const BS_INITIAL_DELAY_MS = 360;
const BS_REPEAT_INTERVAL_MS = 70;

export interface ImeControllerOptions {
  overlay: HTMLElement;
  conn: PalmConn;
  liveMode: boolean;
  onToggleLiveMode: (live: boolean) => void;
  onPasteClipboard: () => void;
  onHaptic: () => void;
  onVisibilityChange?: (open: boolean) => void;
}

export class ImeController {
  private readonly overlay: HTMLElement;
  private readonly conn: PalmConn;
  private readonly onToggleLiveMode: (live: boolean) => void;
  private readonly onPasteClipboard: () => void;
  private readonly onHaptic: () => void;
  private readonly onVisibilityChange?: (open: boolean) => void;

  private readonly modeBtn: HTMLButtonElement;
  private readonly liveWrap: HTMLElement;
  private readonly liveEcho: HTMLElement;
  private readonly liveInput: HTMLInputElement;
  private readonly draftWrap: HTMLElement;
  private readonly draftInput: HTMLTextAreaElement;
  private readonly draftSendBtn: HTMLButtonElement;
  private readonly closeBtn: HTMLButtonElement;
  private readonly pasteBtn: HTMLButtonElement;
  private readonly backspaceBtn: HTMLButtonElement;
  private readonly modBtns: Map<ModKey, HTMLButtonElement>;

  private openState = false;
  private liveMode: boolean;
  private composing = false;
  private lastEcho = "";
  private bsPointerId: number | null = null;
  private bsDelayTimer: number | null = null;
  private bsRepeatTimer: number | null = null;

  private readonly onViewportChange: () => void;

  constructor(opts: ImeControllerOptions) {
    this.overlay = opts.overlay;
    this.conn = opts.conn;
    this.liveMode = opts.liveMode;
    this.onToggleLiveMode = opts.onToggleLiveMode;
    this.onPasteClipboard = opts.onPasteClipboard;
    this.onHaptic = opts.onHaptic;
    this.onVisibilityChange = opts.onVisibilityChange;

    this.modeBtn = this.q<HTMLButtonElement>("#ime-mode-btn");
    this.liveWrap = this.q<HTMLElement>("#ime-live-wrap");
    this.liveEcho = this.q<HTMLElement>("#ime-live-echo");
    this.liveInput = this.q<HTMLInputElement>("#ime-live-input");
    this.draftWrap = this.q<HTMLElement>("#ime-draft-wrap");
    this.draftInput = this.q<HTMLTextAreaElement>("#ime-draft-input");
    this.draftSendBtn = this.q<HTMLButtonElement>("#ime-draft-send");
    this.closeBtn = this.q<HTMLButtonElement>("#ime-close-btn");
    this.pasteBtn = this.q<HTMLButtonElement>("#ime-paste-btn");
    this.backspaceBtn = this.q<HTMLButtonElement>("#ime-bs-btn");

    this.modBtns = new Map<ModKey, HTMLButtonElement>();
    this.overlay.querySelectorAll<HTMLButtonElement>("[data-ime-mod]").forEach((btn) => {
      const mod = btn.dataset.imeMod as ModKey | undefined;
      if (mod) this.modBtns.set(mod, btn);
    });

    this.onViewportChange = () => this.syncViewportPosition();

    this.bindAccessoryStrip();
    this.bindLiveInput();
    this.bindDraftInput();
    this.bindModeAndClose();

    if (typeof window !== "undefined" && window.visualViewport) {
      window.visualViewport.addEventListener("resize", this.onViewportChange);
      window.visualViewport.addEventListener("scroll", this.onViewportChange);
    }

    this.applyModeUi();
    this.resetLiveField();
  }

  private q<T extends HTMLElement>(selector: string): T {
    const el = this.overlay.querySelector<T>(selector);
    if (!el) throw new Error(`Missing IME element: ${selector}`);
    return el;
  }

  get isOpen(): boolean {
    return this.openState;
  }

  open(): void {
    if (this.openState) {
      this.focusActiveInput();
      return;
    }
    this.openState = true;
    this.overlay.hidden = false;
    this.overlay.classList.add("is-open");
    this.syncViewportPosition();
    this.applyModeUi();
    if (this.liveMode) {
      this.resetLiveField();
    }
    this.onVisibilityChange?.(true);
    // Focus synchronously inside user gesture so iOS Safari opens the soft keyboard.
    this.focusActiveInput();
  }

  close(): void {
    if (!this.openState) return;
    this.stopBackspaceRepeat();
    this.openState = false;
    this.composing = false;
    this.liveInput.blur();
    this.draftInput.blur();
    this.overlay.classList.remove("is-open");
    this.overlay.hidden = true;
    this.overlay.style.bottom = "0px";
    this.onVisibilityChange?.(false);
  }

  syncState(snap: ConnSnapshot, liveMode: boolean): void {
    if (this.liveMode !== liveMode) {
      this.liveMode = liveMode;
      this.applyModeUi();
    }
    this.pasteBtn.hidden = !snap.clipboardEnabled;
    this.syncModifiers(snap.modifiers, snap.hostOs);
  }

  destroy(): void {
    this.stopBackspaceRepeat();
    if (typeof window !== "undefined" && window.visualViewport) {
      window.visualViewport.removeEventListener("resize", this.onViewportChange);
      window.visualViewport.removeEventListener("scroll", this.onViewportChange);
    }
  }

  private syncViewportPosition(): void {
    if (!this.openState) return;
    const vv = window.visualViewport;
    if (!vv) {
      this.overlay.style.bottom = "0px";
      return;
    }
    const bottomInset = Math.max(0, Math.round(window.innerHeight - (vv.height + vv.offsetTop)));
    this.overlay.style.bottom = `${bottomInset}px`;
  }

  private focusActiveInput(): void {
    const el = this.liveMode ? this.liveInput : this.draftInput;
    try {
      el.focus({ preventScroll: true });
    } catch {
      el.focus();
    }
    if (this.liveMode) {
      try {
        el.setSelectionRange(el.value.length, el.value.length);
      } catch {
        // ignore
      }
    }
  }

  private applyModeUi(): void {
    this.modeBtn.textContent = this.liveMode ? "直出" : "草稿";
    this.modeBtn.classList.toggle("is-live", this.liveMode);
    this.liveWrap.hidden = !this.liveMode;
    this.draftWrap.hidden = this.liveMode;
    this.updateEchoUi();
  }

  private updateEchoUi(): void {
    if (this.composing) {
      this.liveEcho.hidden = true;
      return;
    }
    this.liveEcho.hidden = false;
    if (this.lastEcho) {
      this.liveEcho.textContent = `已发：${this.lastEcho}`;
      this.liveEcho.classList.add("has-echo");
    } else {
      this.liveEcho.textContent = "直接打字或语音输入（自动上屏）";
      this.liveEcho.classList.remove("has-echo");
    }
  }

  private resetLiveField(): void {
    this.liveInput.value = SENTINEL;
    try {
      this.liveInput.setSelectionRange(1, 1);
    } catch {
      // ignore
    }
  }

  private syncModifiers(mods: ModifierBarState, hostOs: string): void {
    const isMac = hostOs.toLowerCase() === "macos";
    const labels: Record<ModKey, string> = isMac
      ? { cmd: "⌘", alt: "⌥", ctrl: "⌃", shift: "⇧" }
      : { cmd: "Win", alt: "Alt", ctrl: "Ctrl", shift: "⇧" };

    for (const [k, btn] of this.modBtns) {
      const st = mods[k];
      btn.textContent = labels[k];
      btn.dataset.state = st;
      btn.classList.toggle("is-sticky", st === "sticky");
      btn.classList.toggle("is-locked", st === "locked");
      btn.setAttribute("aria-pressed", st !== "off" ? "true" : "false");
    }
  }

  private hasAnyModifier(): boolean {
    const m = this.conn.state.modifiers;
    return m.cmd !== "off" || m.alt !== "off" || m.ctrl !== "off" || m.shift !== "off";
  }

  private commitLiveText(raw: string): void {
    const clean = raw.replace(/\u200B/g, "");
    if (!clean) return;

    if (clean === "\n" || clean === "\r\n") {
      this.lastEcho = "";
      this.conn.sendKeyTap("enter");
      this.updateEchoUi();
      return;
    }

    // If a modifier (⌘/Ctrl/Alt/Shift) is active and user enters a single ASCII char, dispatch key combo.
    if (this.hasAnyModifier() && clean.length === 1 && /^[a-zA-Z0-9]$/.test(clean)) {
      this.conn.sendKeyTap(clean.toLowerCase());
      this.updateEchoUi();
      return;
    }

    const parts = clean.split(/\r?\n/);
    for (let i = 0; i < parts.length; i++) {
      if (parts[i]) {
        this.conn.sendText(parts[i]);
        this.lastEcho = (this.lastEcho + parts[i]).slice(-18);
      }
      if (i < parts.length - 1) {
        this.conn.sendKeyTap("enter");
        this.lastEcho = "";
      }
    }
    this.updateEchoUi();
  }

  private sendOneBackspace(): void {
    if (this.lastEcho.length > 0) {
      this.lastEcho = Array.from(this.lastEcho).slice(0, -1).join("");
    }
    this.conn.sendBackspace(1);
    this.updateEchoUi();
  }

  private bindAccessoryStrip(): void {
    // Prevent stealing focus from active input when tapping accessory strip keys
    const keepFocus = (e: Event) => {
      e.preventDefault();
    };

    this.overlay.querySelectorAll<HTMLButtonElement>("[data-ime-key]").forEach((btn) => {
      btn.addEventListener("pointerdown", keepFocus);
      btn.addEventListener("click", (e) => {
        e.preventDefault();
        const key = btn.dataset.imeKey;
        if (!key) return;
        this.onHaptic();
        this.conn.sendKeyTap(key);
        this.focusActiveInput();
      });
    });

    this.pasteBtn.addEventListener("pointerdown", keepFocus);
    this.pasteBtn.addEventListener("click", (e) => {
      e.preventDefault();
      this.onHaptic();
      this.onPasteClipboard();
      this.focusActiveInput();
    });

    for (const [mod, btn] of this.modBtns) {
      btn.addEventListener("pointerdown", keepFocus);
      btn.addEventListener("click", (e) => {
        e.preventDefault();
        this.onHaptic();
        this.conn.tapModifier(mod);
        this.focusActiveInput();
      });
    }

    // Hold-to-repeat Backspace (pointer events only — no duplicate click handler!)
    this.backspaceBtn.addEventListener("pointerdown", (e) => {
      e.preventDefault();
      if (this.bsPointerId !== null) return;
      this.bsPointerId = e.pointerId;
      try {
        this.backspaceBtn.setPointerCapture(e.pointerId);
      } catch {
        // ignore
      }
      this.backspaceBtn.classList.add("is-pressed");
      this.onHaptic();
      this.sendOneBackspace();
      this.bsDelayTimer = window.setTimeout(() => {
        this.bsDelayTimer = null;
        this.bsRepeatTimer = window.setInterval(() => {
          this.sendOneBackspace();
        }, BS_REPEAT_INTERVAL_MS);
      }, BS_INITIAL_DELAY_MS);
    });

    const releaseBs = (e: PointerEvent) => {
      if (this.bsPointerId !== e.pointerId) return;
      this.stopBackspaceRepeat();
    };

    this.backspaceBtn.addEventListener("pointerup", releaseBs);
    this.backspaceBtn.addEventListener("pointercancel", releaseBs);
    this.backspaceBtn.addEventListener("lostpointercapture", () => {
      this.stopBackspaceRepeat();
    });
    this.backspaceBtn.addEventListener("click", (e) => {
      e.preventDefault();
    });
  }

  private stopBackspaceRepeat(): void {
    this.bsPointerId = null;
    this.backspaceBtn.classList.remove("is-pressed");
    if (this.bsDelayTimer !== null) {
      clearTimeout(this.bsDelayTimer);
      this.bsDelayTimer = null;
    }
    if (this.bsRepeatTimer !== null) {
      clearInterval(this.bsRepeatTimer);
      this.bsRepeatTimer = null;
    }
  }

  private bindLiveInput(): void {
    this.liveInput.addEventListener("compositionstart", () => {
      this.composing = true;
      this.updateEchoUi();
    });

    this.liveInput.addEventListener("compositionend", () => {
      this.composing = false;
      const val = this.liveInput.value;
      this.resetLiveField();
      this.commitLiveText(val);
      this.updateEchoUi();
    });

    this.liveInput.addEventListener("input", (ev) => {
      const ie = ev as InputEvent;
      if (this.composing || ie.isComposing) return;
      const val = this.liveInput.value;
      if (val.length === 0) {
        // Sentinel was deleted via soft-keyboard Backspace.
        this.resetLiveField();
        this.sendOneBackspace();
        return;
      }
      const stripped = val.replace(/\u200B/g, "");
      if (stripped.length > 0) {
        this.resetLiveField();
        this.commitLiveText(stripped);
      } else if (val !== SENTINEL) {
        this.resetLiveField();
      }
    });

    this.liveInput.addEventListener("keydown", (e) => {
      if (this.composing || e.isComposing) return;
      if (e.key === "Enter") {
        e.preventDefault();
        this.lastEcho = "";
        this.conn.sendKeyTap("enter");
        this.updateEchoUi();
      } else if (e.key === "Escape") {
        e.preventDefault();
        this.close();
      } else if (e.key === "Tab") {
        e.preventDefault();
        this.conn.sendKeyTap("tab");
      } else if (e.key === "Backspace" && this.liveInput.value === SENTINEL) {
        e.preventDefault();
        this.sendOneBackspace();
      }
    });
  }

  private bindDraftInput(): void {
    const autoGrow = () => {
      this.draftInput.style.height = "auto";
      const nextH = Math.min(76, Math.max(36, this.draftInput.scrollHeight));
      this.draftInput.style.height = `${nextH}px`;
      this.draftSendBtn.disabled = this.draftInput.value.length === 0;
    };

    const sendDraft = () => {
      const text = this.draftInput.value;
      if (!text) return;
      this.onHaptic();
      this.commitLiveText(text);
      this.draftInput.value = "";
      autoGrow();
      this.focusActiveInput();
    };

    this.draftInput.addEventListener("input", autoGrow);
    this.draftInput.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        this.close();
      } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        sendDraft();
      }
    });

    this.draftSendBtn.addEventListener("pointerdown", (e) => e.preventDefault());
    this.draftSendBtn.addEventListener("click", (e) => {
      e.preventDefault();
      sendDraft();
    });
    this.draftSendBtn.disabled = true;
  }

  private bindModeAndClose(): void {
    this.modeBtn.addEventListener("pointerdown", (e) => e.preventDefault());
    this.modeBtn.addEventListener("click", (e) => {
      e.preventDefault();
      this.onHaptic();
      this.liveMode = !this.liveMode;
      this.onToggleLiveMode(this.liveMode);
      this.applyModeUi();
      if (this.liveMode) this.resetLiveField();
      this.focusActiveInput();
    });

    this.closeBtn.addEventListener("click", (e) => {
      e.preventDefault();
      this.close();
    });
  }
}
