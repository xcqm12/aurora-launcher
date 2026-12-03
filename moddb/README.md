# 中文名搜索库（模组 + 整合包）

`moddb.json.gz` 是 Aurora 中文精准匹配用的「MC百科中文名 ↔ 英文名」映射库
（gzip 压缩 JSON，schema v2：条目为 `[wiki_id, 中文名, 英文名, kind]`，
kind = `mod` / `modpack`），由 `scripts/sync-mcmod-db.py` 从 MC百科公开列表生成。

- 重建：`python3 scripts/sync-mcmod-db.py --out build/moddb.json.gz`
  （模组 `modlist.html` 约 1033 页 + 整合包 `modpack.html` 约 49 页；页面缓存在
  `scripts/.syncdb`，默认 20 小时有效，`--refresh` 强制重抓）
- 服务端每天自动同步：45.205.23.64 上 `aurora-moddb-sync.timer`（04:20），
  产物直接写到 `https://mc.qlm.org.cn/moddb.json.gz`（启动器首选源）
- 静态快照发布：本目录随仓库走 jsDelivr
  （`cdn.jsdelivr.net/gh/xcqm12/aurora-launcher@main/moddb/moddb.json.gz`），
  同时作为 Release 资产与分发站 `download/moddb.json.gz` 提供
- 旧版分类目录构建脚本 `scripts/build-mcmod-db.py` 仅覆盖一个模组分类，
  已由 `sync-mcmod-db.py` 取代
- 数据为事实性名称映射（条目 ID/中文名/英文名），版权归 MC百科；仅供搜索索引使用
