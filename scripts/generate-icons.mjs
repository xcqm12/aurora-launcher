import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

const crcTable = (() => {
  const table = new Int32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c;
  }
  return table;
})();

function crc32(buffer) {
  let c = -1;
  for (let i = 0; i < buffer.length; i++) c = crcTable[(c ^ buffer[i]) & 0xff] ^ (c >>> 8);
  return (c ^ -1) >>> 0;
}

function chunk(type, data) {
  const length = Buffer.alloc(4);
  length.writeUInt32BE(data.length);
  const typeBuffer = Buffer.from(type, "ascii");
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([typeBuffer, data])));
  return Buffer.concat([length, typeBuffer, data, crc]);
}

function encodePng(width, height, rgba) {
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header[8] = 8;
  header[9] = 6;
  const rows = Buffer.alloc((width * 4 + 1) * height);
  for (let y = 0; y < height; y++) {
    rows[y * (width * 4 + 1)] = 0;
    rgba.copy(rows, y * (width * 4 + 1) + 1, y * width * 4, (y + 1) * width * 4);
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", header),
    chunk("IDAT", zlib.deflateSync(rows, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

function mix(a, b, t) {
  return a + (b - a) * t;
}

// 桌面图标和安卓资源共用同一套绘制代码，所以这里分成两层：
// plate=true 画"夜空底板 + 星芒"合成图（桌面用，默认路径的算术与旧版逐位一致）；
// plate=false 只画星芒/极光带本身并带上 alpha（安卓自适应图标的前景层要透明底板）。
// shrink>1 把图案往中心缩，用来把画面塞进自适应图标 66/108 的安全区。
function render(size, { corner = 0.22, shrink = 1, plate = true, circle = 0 } = {}) {
  const rgba = Buffer.alloc(size * size * 4);
  const s = size;
  for (let y = 0; y < s; y++) {
    for (let x = 0; x < s; x++) {
      const i = (y * s + x) * 4;
      const cx = (x + 0.5) / s;
      const cy = (y + 0.5) / s;
      const nx = shrink === 1 ? cx : 0.5 + (cx - 0.5) * shrink;
      const ny = shrink === 1 ? cy : 0.5 + (cy - 0.5) * shrink;
      const dx = nx - 0.5;
      const dy = ny - 0.52;

      let r = plate ? mix(9, 20, ny) : 0;
      let g = plate ? mix(14, 30, ny) : 0;
      let b = plate ? mix(26, 52, ny) : 0;
      let a = plate ? 255 : 0;
      // 前景层用预乘累加：mix(c, t, k) 等价于 source-over，所以叠出来的颜色和桌面版一致。
      let pr = 0;
      let pg = 0;
      let pb = 0;
      let pa = 0;
      const paint = (tr, tg, tb, k) => {
        if (k <= 0) return;
        if (plate) {
          r = mix(r, tr, k);
          g = mix(g, tg, k);
          b = mix(b, tb, k);
          return;
        }
        pa = k + pa * (1 - k);
        pr = tr * k + pr * (1 - k);
        pg = tg * k + pg * (1 - k);
        pb = tb * k + pb * (1 - k);
      };

      if (corner > 0) {
        const qx = Math.max(Math.abs(cx - 0.5) - (0.5 - corner), 0);
        const qy = Math.max(Math.abs(cy - 0.5) - (0.5 - corner), 0);
        if (Math.hypot(qx, qy) > corner) a = 0;
      }
      if (circle > 0 && Math.hypot(cx - 0.5, cy - 0.5) > circle) a = 0;

      const glow = Math.max(0, 1 - Math.hypot(nx - 0.72, ny - 0.2) / 0.62);
      if (plate) {
        r = mix(r, 26, glow * 0.5);
        g = mix(g, 58, glow * 0.5);
        b = mix(b, 74, glow * 0.5);
      }

      for (const [offset, strength, width] of [
        [0.32, 0.5, 0.035],
        [0.42, 0.34, 0.026],
      ]) {
        const wave = offset + 0.035 * Math.sin((nx - 0.5) * 6.2 + 0.4);
        const band = Math.abs(ny - wave);
        if (band < width) {
          const k = (1 - band / width) * strength;
          paint(96, 214, 236, k);
        }
      }

      const radius = Math.hypot(dx, dy);
      const angle = Math.atan2(dy, dx);
      const profile = 0.34 + 0.66 * Math.pow(Math.abs(Math.cos(2 * angle)), 2.6);
      const starEdge = radius / (0.3 * profile);
      if (starEdge < 1) {
        const t = Math.pow(1 - starEdge, 0.55);
        paint(150, 247, 206, t);
      } else if (starEdge < 1.13) {
        const halo = (1.13 - starEdge) / 0.13;
        paint(120, 240, 200, halo * 0.35);
      }

      const vignette = Math.max(0, Math.hypot(dx, dy) - 0.42);
      const dim = Math.max(0.55, 1 - vignette * 1.1);
      if (plate) {
        r *= dim;
        g *= dim;
        b *= dim;
        rgba[i] = Math.round(Math.min(255, Math.max(0, r)));
        rgba[i + 1] = Math.round(Math.min(255, Math.max(0, g)));
        rgba[i + 2] = Math.round(Math.min(255, Math.max(0, b)));
        rgba[i + 3] = a;
      } else {
        const k = pa > 0 ? dim / pa : 0;
        rgba[i] = Math.round(Math.min(255, Math.max(0, pr * k)));
        rgba[i + 1] = Math.round(Math.min(255, Math.max(0, pg * k)));
        rgba[i + 2] = Math.round(Math.min(255, Math.max(0, pb * k)));
        rgba[i + 3] = Math.round(Math.min(255, pa * 255));
      }
    }
  }
  return encodePng(s, s, rgba);
}

function ico(images) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(images.length, 4);
  const entries = [];
  let offset = 6 + images.length * 16;
  for (const { size, data } of images) {
    const entry = Buffer.alloc(16);
    entry[0] = size >= 256 ? 0 : size;
    entry[1] = size >= 256 ? 0 : size;
    entry[2] = 0;
    entry[3] = 0;
    entry.writeUInt16LE(1, 4);
    entry.writeUInt16LE(32, 6);
    entry.writeUInt32LE(data.length, 8);
    entry.writeUInt32LE(offset, 12);
    entries.push(entry);
    offset += data.length;
  }
  return Buffer.concat([header, ...entries, ...images.map((image) => image.data)]);
}

const outDir = path.join(process.cwd(), "src-tauri", "icons");
fs.mkdirSync(outDir, { recursive: true });
const large = render(1024);
fs.writeFileSync(path.join(outDir, "icon.png"), large);
fs.writeFileSync(path.join(outDir, "32x32.png"), render(32));
fs.writeFileSync(path.join(outDir, "128x128.png"), render(128));
fs.writeFileSync(path.join(outDir, "128x128@2x.png"), render(256));
fs.writeFileSync(
  path.join(outDir, "icon.ico"),
  ico([16, 24, 32, 48, 64, 128, 256].map((size) => ({ size, data: render(size) }))),
);
console.log(`Generated Aurora icons in ${outDir}`);

// 安卓那套不能照抄桌面版：桌面图自带圆角透明，而启动器还会再套一层自己的遮罩，
// 于是圆角外面又叠一个圆/方遮罩，边角会露馅。所以位图版一律满幅绘制，
// _round 用圆形遮罩；API 26+ 走自适应图标（透明前景 + 矢量底板）。
const ANDROID = path.join(process.cwd(), "src-tauri", "gen", "android", "app", "src", "main", "res");
const DENSITY = { mdpi: 48, hdpi: 72, xhdpi: 96, xxhdpi: 144, xxxhdpi: 192 };
const FOREGROUND = { mdpi: 108, hdpi: 162, xhdpi: 216, xxhdpi: 324, xxxhdpi: 432 };
// 自适应图标只有中央 66/108 一定可见，图案按 1.15 缩进安全区（极光带允许被遮罩裁掉）。
const SHRINK = 1.15;

for (const [dpi, px] of Object.entries(DENSITY)) {
  const dir = path.join(ANDROID, `mipmap-${dpi}`);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, "ic_launcher.png"), render(px, { corner: 0 }));
  fs.writeFileSync(path.join(dir, "ic_launcher_round.png"), render(px, { corner: 0, circle: 0.5 }));
  fs.writeFileSync(
    path.join(dir, "ic_launcher_foreground.png"),
    render(FOREGROUND[dpi], { corner: 0, plate: false, shrink: SHRINK }),
  );
}

// 底板渐变取桌面版同一组端点：mix(9,20,ny) / mix(14,30,ny) / mix(26,52,ny)。
fs.writeFileSync(
  path.join(ANDROID, "drawable", "ic_launcher_background.xml"),
  `<?xml version="1.0" encoding="utf-8"?>
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    xmlns:aapt="http://schemas.android.com/aapt"
    android:width="108dp"
    android:height="108dp"
    android:viewportWidth="108"
    android:viewportHeight="108">
    <path android:pathData="M0,0h108v108h-108z">
        <aapt:attr name="android:fillColor">
            <gradient
                android:type="linear"
                android:startX="0" android:startY="0"
                android:endX="0" android:endY="108">
                <item android:offset="0" android:color="#FF090E1A" />
                <item android:offset="1" android:color="#FF141E34" />
            </gradient>
        </aapt:attr>
    </path>
    <path android:pathData="M0,0h108v108h-108z">
        <aapt:attr name="android:fillColor">
            <gradient
                android:type="radial"
                android:centerX="78" android:centerY="22" android:gradientRadius="67">
                <item android:offset="0" android:color="#801A3A4A" />
                <item android:offset="1" android:color="#001A3A4A" />
            </gradient>
        </aapt:attr>
    </path>
</vector>
`,
);

// 以前这个工程根本没有 mipmap-anydpi-v26，清单只引用 @mipmap/ic_launcher，
// 于是 API 26+ 也拿位图当图标、被启动器硬套遮罩。补上自适应图标 + roundIcon 声明。
const anydpi = path.join(ANDROID, "mipmap-anydpi-v26");
fs.mkdirSync(anydpi, { recursive: true });
const adaptiveIcon = () => `<?xml version="1.0" encoding="utf-8"?>
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@drawable/ic_launcher_background" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
</adaptive-icon>
`;
fs.writeFileSync(path.join(anydpi, "ic_launcher.xml"), adaptiveIcon());
fs.writeFileSync(path.join(anydpi, "ic_launcher_round.xml"), adaptiveIcon());
// Android Studio 模板留下的绿色机器人前景，没有任何引用，留着只会让人误以为是品牌图。
fs.rmSync(path.join(ANDROID, "drawable-v24", "ic_launcher_foreground.xml"), { force: true });
console.log(`Generated Android launcher icons in ${ANDROID}`);
