# 中文名搜索库（模组 + 整合包）

`moddb.json.gz` 是 Aurora 中文精准匹配用的「MC百科中文名 ↔ 英文名」映射库
（gzip 压缩 JSON，schema v2：条目为 `[wiki_id, 中文名, 英文名, kind]`，
kind = `mod` / `modpack`），由 `scripts/sync-mcmod-db.py` 从 MC百科公开列表生成。

- 重建：`python3 scripts/sync-mcmod-db.py --out build/moddb.json.gz`
  （模组 `modlist.html` 约 1033 页 + 整合包 `modpack.html` 约 49 页；页面缓存在
  `scripts/.syncdb`，默认 20 小时有效，`--refresh` 强制重抓；1 req/s，跑完约半小时）
- 服务端每天自动同步（两段式，2026-12-25 起）：
  1. **抓取**在 154.222.28.228：`aurora-moddb-crawl.timer`（03:30）跑
     `sync-mcmod-db.py --out /www/wwwroot/mcdles.us.ci/download/moddb.json.gz --no-sign`。
     45.205.23.64 的出口 IP 自 2026-12-08 起被 MC百科防火墙封禁，只能从 154 抓。
  2. **签名发布**在 45：`aurora-moddb-sync.timer`（04:20）跑
     `refresh-moddb-from-mirror.py`，从 `https://mcdles.us.ci/download/moddb.json.gz`
     拉回产物，校验 schema / 条目数 / 时间戳必须比线上更新，再签名并安装到
     `mc.qlm.org.cn`（启动器首选源）与 `aurora.qlm.org.cn/download`。
     校验不过或镜像不比线上新 → 保持原文件不动，不会把好库换成坏库。
- 签名：同目录生成 `moddb.json.gz.sig`（ECDSA P-256 / SHA-256，
  `openssl dgst -sha256 -sign /root/moddb-sign.key`）。启动器内置公钥
  （`src-tauri/src/moddb.rs` 的 `MODDB_SIGN_PUBKEY_B64`），验签失败的源直接跳过，
  没有签名的源才作为无签名兜底。私钥只在 45，仓库里没有；
  45 签的是 154 抓取的内容，所以签字前的内容校验（条目结构、长度、时间戳）
  是必需的，旧文件每次发布前备份到 `45:/root/moddb-backup/`。
- 静态快照发布：启动器里的 jsDelivr 兜底源按 **tag** 固定
  （`cdn.jsdelivr.net/gh/xcqm12/aurora-launcher@v0.7.5/moddb/moddb.json.gz`），
  因为 jsDelivr 对 `@main` 会缓存数天，刷新库后会出现「旧 .gz + 新 .sig」
  这种对不上的组合（验签失败 → 整个源被跳过）；tag 指向的提交里两个文件
  一起落地，永远一致。改这行要和版本发布一起做。
  本目录一并放 `.sig`，这样 jsDelivr / GitHub raw 两个兜底源也是可验证的；
  同一对文件也作为分发站 `download/moddb.json.gz(.sig)` 提供。
- 复核：`cargo test --offline --lib -- --ignored published`
  （需 `MODDB_SIG_FIXTURE` / `MODDB_SIG_FILE` 指向线上下载的 gz 与 sig）
- 旧版分类目录构建脚本 `scripts/build-mcmod-db.py` 仅覆盖一个模组分类，
  已由 `sync-mcmod-db.py` 取代
- 数据为事实性名称映射（条目 ID/中文名/英文名），版权归 MC百科；仅供搜索索引使用
