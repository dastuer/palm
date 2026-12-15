// Palm Protocol v2 authenticated HTTP streaming file transfer client.
// Endpoints: GET /api/files, POST /api/files/upload, GET /api/files/:id

import { encodeFilenameRfc3986 } from "./proto";
import type { FileOffer, FileReceived } from "./proto";

export const MAX_UPLOAD_BYTES = 2 * 1024 * 1024 * 1024; // 2 GiB

export type OfferLocalStatus = "pending" | "downloading" | "downloaded" | "failed";

export interface OfferItem extends FileOffer {
  localStatus: OfferLocalStatus;
}

export interface ActiveTransfer {
  direction: "upload" | "download";
  offerId?: string;
  fileName: string;
  loaded: number;
  total: number;
  fraction: number; // 0..1 or -1 if indeterminate
  bytesPerSec: number;
  queueIndex: number;
  queueTotal: number;
}

export interface FileTransferSnapshot {
  offers: OfferItem[];
  sent: FileReceived[];
  active: ActiveTransfer | null;
  pendingCount: number;
  bannerOffer: OfferItem | null;
}

export interface FileTransferDeps {
  getBaseUrl: () => string | null;
  getToken: () => string | null;
  sendFileAck: (id: string, status: "downloaded" | "dismissed") => void;
  onChange: (snap: FileTransferSnapshot) => void;
  onNotify?: (msg: string) => void;
}

export class FileTransferClient {
  private readonly deps: FileTransferDeps;
  private offers: OfferItem[] = [];
  private sent: FileReceived[] = [];
  private active: ActiveTransfer | null = null;
  private bannerOfferId: string | null = null;

  private activeXhr: XMLHttpRequest | null = null;
  private uploadQueue: File[] = [];
  private uploadQueueTotal = 0;
  private uploadQueueDone = 0;
  private uploading = false;

  constructor(deps: FileTransferDeps) {
    this.deps = deps;
  }

  get snapshot(): FileTransferSnapshot {
    const pendingCount = this.offers.filter((o) => o.localStatus !== "downloaded").length;
    const bannerOffer = this.bannerOfferId
      ? (this.offers.find((o) => o.id === this.bannerOfferId && o.localStatus !== "downloaded") ?? null)
      : null;
    return {
      offers: this.offers.slice(),
      sent: this.sent.slice(),
      active: this.active ? { ...this.active } : null,
      pendingCount,
      bannerOffer,
    };
  }

  private emit(): void {
    this.deps.onChange(this.snapshot);
  }

  reset(): void {
    this.cancelActive();
    this.offers = [];
    this.sent = [];
    this.active = null;
    this.bannerOfferId = null;
    this.emit();
  }

  dismissBanner(): void {
    if (this.bannerOfferId !== null) {
      this.bannerOfferId = null;
      this.emit();
    }
  }

  onFileOffer(offer: FileOffer): void {
    const existingIdx = this.offers.findIndex((o) => o.id === offer.id);
    const localStatus: OfferLocalStatus =
      offer.status === "downloaded" ? "downloaded" : "pending";
    const item: OfferItem = { ...offer, localStatus };
    if (existingIdx >= 0) {
      this.offers[existingIdx] = item;
    } else {
      this.offers.unshift(item);
    }
    if (localStatus !== "downloaded") {
      this.bannerOfferId = item.id;
    }
    this.emit();
  }

  onFileRemoved(id: string): void {
    const before = this.offers.length;
    this.offers = this.offers.filter((o) => o.id !== id);
    if (this.bannerOfferId === id) {
      this.bannerOfferId = null;
    }
    if (this.offers.length !== before) {
      this.emit();
    }
  }

  async refresh(): Promise<void> {
    const base = this.deps.getBaseUrl();
    const token = this.deps.getToken();
    if (!base || !token) return;
    try {
      const res = await fetch(`${base}/api/files`, {
        method: "GET",
        headers: { Authorization: `Bearer ${token}` },
        cache: "no-store",
      });
      if (!res.ok) return;
      const data = (await res.json()) as {
        offers?: FileOffer[];
        received?: FileReceived[];
      };
      const prevMap = new Map(this.offers.map((o) => [o.id, o]));
      const nextOffers: OfferItem[] = (Array.isArray(data.offers) ? data.offers : []).map((o) => {
        const prev = prevMap.get(o.id);
        let localStatus: OfferLocalStatus = "pending";
        if (o.status === "downloaded" || prev?.localStatus === "downloaded") {
          localStatus = "downloaded";
        } else if (prev?.localStatus === "downloading") {
          localStatus = "downloading";
        } else if (prev?.localStatus === "failed") {
          localStatus = "failed";
        }
        return { ...o, localStatus };
      });
      this.offers = nextOffers;
      this.sent = Array.isArray(data.received) ? data.received : [];
      if (this.bannerOfferId && !this.offers.some((o) => o.id === this.bannerOfferId)) {
        this.bannerOfferId = null;
      }
      this.emit();
    } catch {
      // ignore transient network failure
    }
  }

  uploadFiles(files: FileList | File[]): void {
    const list = Array.from(files);
    if (list.length === 0) return;
    const base = this.deps.getBaseUrl();
    const token = this.deps.getToken();
    if (!base || !token) {
      this.deps.onNotify?.("请先连接支持文件互传的电脑");
      return;
    }
    const valid: File[] = [];
    for (const f of list) {
      if (f.size > MAX_UPLOAD_BYTES) {
        this.deps.onNotify?.(`「${f.name}」超过 2 GB 传输上限`);
      } else {
        valid.push(f);
      }
    }
    if (valid.length === 0) return;

    if (!this.uploading) {
      this.uploadQueue = valid;
      this.uploadQueueTotal = valid.length;
      this.uploadQueueDone = 0;
      void this.drainUploadQueue();
    } else {
      this.uploadQueue.push(...valid);
      this.uploadQueueTotal += valid.length;
      if (this.active && this.active.direction === "upload") {
        this.active = { ...this.active, queueTotal: this.uploadQueueTotal };
        this.emit();
      }
    }
  }

  private async drainUploadQueue(): Promise<void> {
    this.uploading = true;
    let succeeded = 0;
    try {
      while (this.uploadQueue.length > 0) {
        const file = this.uploadQueue.shift();
        if (!file) break;
        const ok = await this.uploadSingle(file, this.uploadQueueDone + 1, this.uploadQueueTotal);
        this.uploadQueueDone++;
        if (ok) succeeded++;
      }
    } finally {
      this.uploading = false;
      this.uploadQueue = [];
      this.uploadQueueTotal = 0;
      this.uploadQueueDone = 0;
      this.active = null;
      this.emit();
      if (succeeded > 0) {
        this.deps.onNotify?.(
          succeeded === 1 ? "文件已发送到电脑" : `已发送 ${succeeded} 个文件到电脑`,
        );
      }
    }
  }

  private uploadSingle(file: File, queueIndex: number, queueTotal: number): Promise<boolean> {
    const base = this.deps.getBaseUrl();
    const token = this.deps.getToken();
    if (!base || !token) return Promise.resolve(false);

    return new Promise<boolean>((resolve) => {
      const xhr = new XMLHttpRequest();
      this.activeXhr = xhr;
      const startMs = Date.now();
      let lastReportMs = 0;

      this.active = {
        direction: "upload",
        fileName: file.name,
        loaded: 0,
        total: file.size,
        fraction: file.size > 0 ? 0 : -1,
        bytesPerSec: 0,
        queueIndex,
        queueTotal,
      };
      this.emit();

      xhr.open("POST", `${base}/api/files/upload`);
      xhr.setRequestHeader("Authorization", `Bearer ${token}`);
      xhr.setRequestHeader("X-Palm-Filename", encodeFilenameRfc3986(file.name));
      const mime = file.type || "application/octet-stream";
      xhr.setRequestHeader("X-Palm-Mime", mime);
      xhr.setRequestHeader("Content-Type", mime);

      xhr.upload.onprogress = (ev) => {
        const now = Date.now();
        if (now - lastReportMs < 80 && ev.loaded < ev.total) return;
        lastReportMs = now;
        const elapsed = Math.max(0.05, (now - startMs) / 1000);
        const total = ev.lengthComputable && ev.total > 0 ? ev.total : file.size;
        this.active = {
          direction: "upload",
          fileName: file.name,
          loaded: ev.loaded,
          total,
          fraction: total > 0 ? Math.min(1, ev.loaded / total) : -1,
          bytesPerSec: ev.loaded / elapsed,
          queueIndex,
          queueTotal,
        };
        this.emit();
      };

      const finish = (ok: boolean) => {
        if (this.activeXhr === xhr) this.activeXhr = null;
        resolve(ok);
      };

      xhr.onload = () => {
        if (xhr.status >= 200 && xhr.status < 300) {
          try {
            const resp = JSON.parse(xhr.responseText) as {
              id?: string;
              name?: string;
              size?: number;
              mime?: string;
            };
            const rec: FileReceived = {
              id: resp.id || `up-${Date.now()}`,
              name: resp.name || file.name,
              size: typeof resp.size === "number" ? resp.size : file.size,
              mime: resp.mime || mime,
              created_at: Math.floor(Date.now() / 1000),
            };
            this.sent = [rec, ...this.sent.filter((s) => s.id !== rec.id)].slice(0, 25);
          } catch {
            // ignore JSON parse issues
          }
          finish(true);
        } else {
          let errMsg = `发送失败 (${xhr.status})`;
          try {
            const body = JSON.parse(xhr.responseText) as { message?: string };
            if (body.message) errMsg = body.message;
          } catch {
            // ignore
          }
          this.deps.onNotify?.(errMsg);
          finish(false);
        }
      };

      xhr.onerror = () => {
        this.deps.onNotify?.(`发送「${file.name}」失败，请检查网络连接`);
        finish(false);
      };

      xhr.onabort = () => {
        finish(false);
      };

      xhr.send(file);
    });
  }

  downloadOffer(offer: FileOffer): void {
    if (this.active) {
      this.deps.onNotify?.("当前有正在进行的传输，请稍候");
      return;
    }
    const base = this.deps.getBaseUrl();
    const token = this.deps.getToken();
    if (!base || !token) {
      this.deps.onNotify?.("连接已断开，无法下载文件");
      return;
    }

    const setStatus = (status: OfferLocalStatus) => {
      const idx = this.offers.findIndex((o) => o.id === offer.id);
      if (idx >= 0) {
        this.offers[idx] = { ...this.offers[idx], localStatus: status };
      }
    };

    setStatus("downloading");
    const xhr = new XMLHttpRequest();
    this.activeXhr = xhr;
    const startMs = Date.now();
    let lastReportMs = 0;

    this.active = {
      direction: "download",
      offerId: offer.id,
      fileName: offer.name,
      loaded: 0,
      total: offer.size,
      fraction: offer.size > 0 ? 0 : -1,
      bytesPerSec: 0,
      queueIndex: 1,
      queueTotal: 1,
    };
    this.emit();

    xhr.open("GET", `${base}/api/files/${encodeURIComponent(offer.id)}`);
    xhr.responseType = "blob";
    xhr.setRequestHeader("Authorization", `Bearer ${token}`);

    xhr.onprogress = (ev) => {
      const now = Date.now();
      if (now - lastReportMs < 80 && (!ev.lengthComputable || ev.loaded < ev.total)) return;
      lastReportMs = now;
      const elapsed = Math.max(0.05, (now - startMs) / 1000);
      const total = ev.lengthComputable && ev.total > 0 ? ev.total : offer.size;
      this.active = {
        direction: "download",
        offerId: offer.id,
        fileName: offer.name,
        loaded: ev.loaded,
        total,
        fraction: total > 0 ? Math.min(1, ev.loaded / total) : -1,
        bytesPerSec: ev.loaded / elapsed,
        queueIndex: 1,
        queueTotal: 1,
      };
      this.emit();
    };

    const cleanup = () => {
      if (this.activeXhr === xhr) this.activeXhr = null;
      this.active = null;
      this.emit();
    };

    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300 && xhr.response instanceof Blob) {
        const blobUrl = URL.createObjectURL(xhr.response);
        const a = document.createElement("a");
        a.href = blobUrl;
        a.download = offer.name;
        a.rel = "noopener";
        a.style.display = "none";
        document.body.appendChild(a);
        a.click();
        a.remove();
        globalThis.setTimeout(() => URL.revokeObjectURL(blobUrl), 15000);

        setStatus("downloaded");
        if (this.bannerOfferId === offer.id) {
          this.bannerOfferId = null;
        }
        this.deps.sendFileAck(offer.id, "downloaded");
        this.deps.onNotify?.(`已开始保存「${offer.name}」`);
        cleanup();
      } else {
        setStatus("failed");
        this.deps.onNotify?.(
          xhr.status === 404 ? "电脑端文件已移除或不存在" : `下载失败 (${xhr.status})`,
        );
        cleanup();
      }
    };

    xhr.onerror = () => {
      setStatus("failed");
      this.deps.onNotify?.(`下载「${offer.name}」失败`);
      cleanup();
    };

    xhr.onabort = () => {
      setStatus("pending");
      cleanup();
    };

    xhr.send();
  }

  dismissOffer(id: string): void {
    this.offers = this.offers.filter((o) => o.id !== id);
    if (this.bannerOfferId === id) {
      this.bannerOfferId = null;
    }
    this.deps.sendFileAck(id, "dismissed");
    this.emit();
  }

  cancelActive(): void {
    this.uploadQueue = [];
    if (this.activeXhr) {
      const xhr = this.activeXhr;
      this.activeXhr = null;
      try {
        xhr.abort();
      } catch {
        // ignore
      }
    }
    if (this.active) {
      this.active = null;
      this.emit();
    }
  }
}
