# 中文名搜索库（模组 + 整合包）

`moddb.json.gz` 是 Aurora 中文精准匹配用的「MC百科中文名 ↔ 英文名」映射库
（gzip 压缩 JSON，schema v2：条目为 `[wiki_id, 中文名, 英文名, kind]`，
kind = `mod` / `modpack`），由 `scripts/sync-mcmod-db.py` 从 MC百科公开列表生成。

- 重建：`python3 scripts/sync-mcmod-db.py --out build/moddb.json.gz`
  （模组 `modlist.html` 约 1033 页 + 整合包 `modpack.html` 约 49 页；页面缓存在
  `scripts/.syncdb`，默认 20 小时有效，`--refresh` 强制重抓；1 req/s，跑完约半小时）
- 服务端每天自动同步：45.205.23.64 上 `aurora-moddb-sync.timer`（04:20），
  产物直接写到 `https://mc.qlm.org.cn/moddb.json.gz`（启动器首选源）。
  ⚠ 45 的出口 IP 自 2026-12-08 起被 MC百科防火墙封禁，这条定时器一直在失败
  （库停在 12-07）；换 154.222.28.228 抓取后把产物拷到 45 再签名发布即可。
- 签名：同目录生成 `moddb.json.gz.sig`（ECDSA P-256 / SHA-256，
  `openssl dgst -sha256 -sign /root/moddb-sign.key`）。启动器内置公钥
  （`src-tauri/src/moddb.rs` 的 `MODDB_SIGN_PUBKEY_B64`），验签失败的源直接跳过，
  没有签名的源才作为无签名兜底。私钥只在 45，仓库里没有。
- 静态快照发布：本目录随仓库走 jsDelivr
  （`cdn.jsdelivr.net/gh/xcqm12/aurora-launcher@main/moddb/moddb.json.gz`），
  同时作为 Release 资产与分发站 `download/moddb.json.gz` 提供；
  本目录一并放 `.sig`，这样 jsDelivr / GitHub raw 两个兜底源也是可验证的。
- 复核：`cargo test --offline --lib -- --ignored published`
  （需 `MODDB_SIG_FIXTURE` / `MODDB_SIG_FILE` 指向线上下载的 gz 与 sig）
- 旧版分类目录构建脚本 `scripts/build-mcmod-db.py` 仅覆盖一个模组分类，
  已由 `sync-mcmod-db.py` 取代
- 数据为事实性名称映射（条目 ID/中文名/英文名），版权归 MC百科；仅供搜索索引使用
