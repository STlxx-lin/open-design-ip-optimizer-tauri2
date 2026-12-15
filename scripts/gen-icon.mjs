// 生成应用图标：src-tauri/icons/icon.png（512×512）与 icon.ico（内嵌 256×256 PNG）。
// 图形与 原型/logo.html 里的 #icon 一致：白色圆角方形 + 1px 发丝描边 + 3×3 候选点阵（左上为强调色选中点）。
// 纯 Node 实现，不引入图像依赖。
import { deflateSync } from 'node:zlib';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const WHITE = [255, 255, 255];
const HAIRLINE = [230, 230, 230]; // 10% 墨色压在白色上
const DOT = [115, 115, 115]; // 55% 墨色压在白色上
const PICK = [255, 79, 0]; // #FF4F00

// 1024 坐标系（与 SVG symbol #icon 一致）
const CENTERS = [332, 512, 692];
const SMALL_R = 32.5;
const PICK_CENTER = [332, 332];
const PICK_R = 80;

function roundedRectSdf(x, y, x0, y0, w, h, r) {
  const cx = x0 + w / 2;
  const cy = y0 + h / 2;
  const qx = Math.abs(x - cx) - (w / 2 - r);
  const qy = Math.abs(y - cy) - (h / 2 - r);
  return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - r;
}

function sample(x, y) {
  const outer = roundedRectSdf(x, y, 0, 0, 1024, 1024, 226);
  if (outer > 0) return null; // 圆角外：透明

  const inner = roundedRectSdf(x, y, 4, 4, 1016, 1016, 222);
  if (inner > 0) return HAIRLINE;

  if (Math.hypot(x - PICK_CENTER[0], y - PICK_CENTER[1]) <= PICK_R) return PICK;

  for (const cy of CENTERS) {
    for (const cx of CENTERS) {
      if (cx === PICK_CENTER[0] && cy === PICK_CENTER[1]) continue;
      if (Math.hypot(x - cx, y - cy) <= SMALL_R) return DOT;
    }
  }
  return WHITE;
}

const SS = 4; // 4×4 超采样抗锯齿

function render(size) {
  const k = 1024 / size;
  const raw = Buffer.alloc((size * 4 + 1) * size);
  for (let py = 0; py < size; py += 1) {
    const rowStart = py * (size * 4 + 1);
    raw[rowStart] = 0; // filter: None
    for (let px = 0; px < size; px += 1) {
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      for (let sy = 0; sy < SS; sy += 1) {
        for (let sx = 0; sx < SS; sx += 1) {
          const x = (px + (sx + 0.5) / SS) * k;
          const y = (py + (sy + 0.5) / SS) * k;
          const c = sample(x, y);
          if (c) {
            r += c[0];
            g += c[1];
            b += c[2];
            a += 255;
          }
        }
      }
      const n = SS * SS;
      const offset = rowStart + 1 + px * 4;
      const alpha = a / n;
      if (alpha > 0) {
        // 预乘还原：只对非透明样本取平均色
        const cov = a / 255;
        raw[offset] = Math.round(r / cov);
        raw[offset + 1] = Math.round(g / cov);
        raw[offset + 2] = Math.round(b / cov);
        raw[offset + 3] = Math.round(alpha);
      } else {
        raw[offset] = 0;
        raw[offset + 1] = 0;
        raw[offset + 2] = 0;
        raw[offset + 3] = 0;
      }
    }
  }
  return raw;
}

const crcTable = new Uint32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

function crc32(buf) {
  let c = 0xffffffff;
  for (const byte of buf) c = crcTable[(c ^ byte) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const length = Buffer.alloc(4);
  length.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, 'ascii'), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([length, body, crc]);
}

function makePng(size) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(render(size), { level: 9 })),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

function makeIco(png, size) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(1, 4);

  const entry = Buffer.alloc(16);
  entry[0] = size >= 256 ? 0 : size;
  entry[1] = size >= 256 ? 0 : size;
  entry[2] = 0;
  entry[3] = 0;
  entry.writeUInt16LE(1, 4);
  entry.writeUInt16LE(32, 6);
  entry.writeUInt32LE(png.length, 8);
  entry.writeUInt32LE(header.length + entry.length, 12);

  return Buffer.concat([header, entry, png]);
}

const dir = resolve(dirname(fileURLToPath(import.meta.url)), '../src-tauri/icons');
mkdirSync(dir, { recursive: true });

writeFileSync(resolve(dir, 'icon.png'), makePng(512));
writeFileSync(resolve(dir, 'icon.ico'), makeIco(makePng(256), 256));
console.log(`icons written: ${dir}`);
