# 模组中文名搜索库

`moddb.json.gz` 是 Aurora 中文精准匹配用的「MC百科中文名 ↔ 英文名」映射库
（gzip 压缩 JSON，当前约 4700 条），由仓库根目录的 `scripts/build-mcmod-db.py`
从 MC百科公开分类目录生成。

- 重建：`python scripts/build-mcmod-db.py`（产物在 `build/moddb.json.gz`，复制到本目录）
- 发布：本目录随仓库走 jsDelivr（`cdn.jsdelivr.net/gh/xcqm12/aurora-launcher@main/moddb/moddb.json.gz`），
  同时作为 Release 资产与分发站 `download/moddb.json.gz` 提供
- 数据为事实性名称映射（模组 ID/中文名/英文名），版权归 MC百科；仅供搜索索引使用
