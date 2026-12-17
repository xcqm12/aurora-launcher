import { spawnSync } from "node:child_process";
import path from "node:path";

const variant = process.argv[2] === "cn" ? "cn" : "standard";
const env = { ...process.env };
if (variant === "cn") {
  env.AURORA_REGION_LOCK = "CN";
  env.CARGO_TARGET_DIR = path.join(process.cwd(), "target", "cn");
}

// Frontend must be built first: tauri's generate_context! embeds ../dist at
// compile time. Run tsc/vite directly to avoid .cmd shims, which spawnSync
// rejects with EINVAL on Windows.
const tsc = spawnSync(
  process.execPath,
  [path.join("node_modules", "typescript", "bin", "tsc"), "--noEmit"],
  { stdio: "inherit", env },
);
if (tsc.status !== 0) process.exit(tsc.status ?? 1);

const vite = spawnSync(
  process.execPath,
  [path.join("node_modules", "vite", "bin", "vite.js"), "build"],
  { stdio: "inherit", env },
);
if (vite.status !== 0) process.exit(vite.status ?? 1);

// Bundle targets are platform-specific: Windows ships NSIS installers,
// Linux ships AppImage (portable) + deb/rpm (installers).
const bundles =
  process.platform === "win32"
    ? ["nsis"]
    : process.platform === "linux"
      ? ["appimage", "deb", "rpm"]
      : ["app", "dmg"];
const args = [
  path.join("node_modules", "@tauri-apps", "cli", "tauri.js"),
  "build",
  "--bundles",
  ...bundles,
];
if (variant === "cn") {
  args.push("--config", path.join("src-tauri", "tauri.cn.conf.json"));
}
// 安装包版本跟随 tag 全量版本（0.7.4.4）。Linux 的 deb/rpm 由包管理器按
// 版本大小判断是否升级，若始终停在 0.7.4，在线更新会被「已是最新版本」
// 跳过；Windows 的「应用和功能」也借此显示真实小版本。
const bundleVersion = (process.env.AURORA_BUILD_VERSION || "").replace(/^v/, "");
if (/^\d+\.\d+\.\d+(\.\d+)?$/.test(bundleVersion)) {
  args.push("--config", JSON.stringify({ version: bundleVersion }));
  console.log(`Bundle version: ${bundleVersion}`);
}
console.log(`Building ${variant} variant...`);
const result = spawnSync(process.execPath, args, { stdio: "inherit", env });
process.exit(result.status ?? 1);
