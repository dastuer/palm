// 生成 Palm v2 PWA 图标（192/512）：与 macOS AppIcon 一致的深色磨砂触控板 + 蓝色指尖涟漪。
// 零依赖：纯 Node 内置 zlib + 手写 PNG 编码。
// 用法：node scripts/gen-icons.mjs

import { deflateSync } from "node:zlib";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

// ---- PNG 编码 ----
const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (const b of buf) c = CRC_TABLE[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([len, body, crc]);
}

function encodePNG(w, h, rgba) {
  const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  const raw = Buffer.alloc(h * (1 + w * 4));
  for (let y = 0; y < h; y++) {
    raw[y * (1 + w * 4)] = 0; // filter none
    rgba.copy(raw, y * (1 + w * 4) + 1, y * w * 4, (y + 1) * w * 4);
  }
  return Buffer.concat([
    sig,
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

// ---- 几何辅助 ----
function sdRoundedBox(px, py, cx, cy, hw, hh, r) {
  const qx = Math.abs(px - cx) - (hw - r);
  const qy = Math.abs(py - cy) - (hh - r);
  const ox = Math.max(qx, 0);
  const oy = Math.max(qy, 0);
  return Math.hypot(ox, oy) + Math.min(Math.max(qx, qy), 0) - r;
}

function blendOver(dst, r, g, b, a) {
  const na = Math.max(0, Math.min(1, a));
  dst[0] = dst[0] * (1 - na) + r * na;
  dst[1] = dst[1] * (1 - na) + g * na;
  dst[2] = dst[2] * (1 - na) + b * na;
}

function drawIcon(size) {
  const px = Buffer.alloc(size * size * 4);
  const S = size;
  const AA = 2;

  // Inner trackpad panel geometry (matching scripts/build-macos.sh aesthetic, safe for maskable icons)
  const padCx = S * 0.5;
  const padCy = S * 0.5;
  const padHw = S * 0.34;
  const padHh = S * 0.31;
  const padR = S * 0.085;
  const padStroke = Math.max(1.2, S * 0.012);

  // Touch ripple center (slightly right & above center, matching macOS icon)
  const touchCx = S * 0.53;
  const touchCy = S * 0.455;
  const outerRingR = S * 0.19;
  const midRingR = S * 0.125;
  const dotR = S * 0.068;

  // Subtle click divider line near bottom of inner trackpad
  const padBottom = padCy + padHh;
  const divY = padBottom - padHh * 2 * 0.24;
  const divHalfW = padHw - S * 0.05;
  const divHalfH = Math.max(0.75, S * 0.0055);

  const sample = [0, 0, 0];

  for (let y = 0; y < S; y++) {
    for (let x = 0; x < S; x++) {
      let accR = 0;
      let accG = 0;
      let accB = 0;

      for (let sy = 0; sy < AA; sy++) {
        for (let sx = 0; sx < AA; sx++) {
          const fx = x + (sx + 0.5) / AA;
          const fy = y + (sy + 0.5) / AA;

          // Base diagonal dark matte gradient (top-left -> bottom-right)
          const t = Math.max(0, Math.min(1, (fx + fy) / (2 * S)));
          sample[0] = 28 * (1 - t) + 12 * t;
          sample[1] = 33 * (1 - t) + 14 * t;
          sample[2] = 43 * (1 - t) + 20 * t;

          // Subtle outer hardware squircle bevel glow
          const outerD = sdRoundedBox(fx, fy, S * 0.5, S * 0.5, S * 0.46, S * 0.46, S * 0.21);
          if (Math.abs(outerD) <= Math.max(1, S * 0.006)) {
            blendOver(sample, 255, 255, 255, 0.06);
          }

          // Inner matte trackpad surface
          const padD = sdRoundedBox(fx, fy, padCx, padCy, padHw, padHh, padR);
          if (padD <= 0) {
            // Subtle vertical sheen on trackpad
            const pt = Math.max(0, Math.min(1, (fy - (padCy - padHh)) / (padHh * 2)));
            const pr = 44 * (1 - pt) + 33 * pt;
            const pg = 51 * (1 - pt) + 39 * pt;
            const pb = 67 * (1 - pt) + 52 * pt;
            blendOver(sample, pr, pg, pb, 0.62);

            // Subtle micro-dots inside trackpad (upper area)
            const gridStep = S * 0.062;
            const gx = ((fx - padCx + gridStep * 100) % gridStep) - gridStep * 0.5;
            const gy = ((fy - padCy + gridStep * 100) % gridStep) - gridStep * 0.5;
            if (Math.hypot(gx, gy) <= Math.max(0.8, S * 0.0042) && fy < divY - S * 0.025) {
              blendOver(sample, 255, 255, 255, 0.08);
            }

            // Soft radial blue glow around fingertip
            const dist = Math.hypot(fx - touchCx, fy - touchCy);
            if (dist < outerRingR * 1.35) {
              const g = 1 - dist / (outerRingR * 1.35);
              blendOver(sample, 59, 130, 246, 0.14 * g * g);
            }

            // Concentric touch ripples + crisp fingertip dot
            if (dist <= outerRingR) {
              blendOver(sample, 59, 130, 246, 0.18);
            }
            if (dist <= midRingR) {
              blendOver(sample, 59, 130, 246, 0.34);
            }
            if (dist <= dotR) {
              // Slight top-left specular lift inside fingertip dot
              const spec = Math.max(
                0,
                1 - Math.hypot(fx - (touchCx - dotR * 0.25), fy - (touchCy - dotR * 0.25)) / (dotR * 1.2),
              );
              const dr = Math.min(255, 94 + 55 * spec);
              const dg = Math.min(255, 166 + 45 * spec);
              const db = 255;
              blendOver(sample, dr, dg, db, 1.0);
            }

            // Bottom click divider line
            if (Math.abs(fy - divY) <= divHalfH && Math.abs(fx - padCx) <= divHalfW) {
              blendOver(sample, 255, 255, 255, 0.16);
            }
          }

          // Trackpad hairline border
          if (Math.abs(padD) <= padStroke * 0.5) {
            blendOver(sample, 255, 255, 255, 0.16);
          }

          accR += sample[0];
          accG += sample[1];
          accB += sample[2];
        }
      }

      const i = (y * S + x) * 4;
      const inv = 1 / (AA * AA);
      px[i] = Math.round(accR * inv);
      px[i + 1] = Math.round(accG * inv);
      px[i + 2] = Math.round(accB * inv);
      px[i + 3] = 255;
    }
  }

  return encodePNG(S, S, px);
}

mkdirSync(join(root, "public", "icons"), { recursive: true });
for (const size of [192, 512]) {
  const buf = drawIcon(size);
  const out = join(root, "public", "icons", `icon-${size}.png`);
  writeFileSync(out, buf);
  console.log("wrote", out, buf.length, "bytes");
}
