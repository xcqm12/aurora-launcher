# OpenAI 兼容聊天接口与消息格式


**本文档引用的文件**

- [ai.rs](../../src-tauri/src/ai.rs)
- [lib.rs](../../src-tauri/src/lib.rs)
- [App.tsx](../../src/App.tsx)
- [api.ts](../../src/api.ts)
- [AuroraCompanionClient.java](../../mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java)
- [XiaoqiClient.java](../../mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java)
- [ClientCompanion.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java)



## 目录

1. [简介](#简介)
2. [本地回环服务协议](#本地回环服务协议)
3. [上游 OpenAI 兼容请求](#上游-openai-兼容请求)
4. [智谱 BigModel 适配](#智谱-bigmodel-适配)
5. [动作协议与解析](#动作协议与解析)
6. [观察事件与玩家记忆](#观察事件与玩家记忆)
7. [请求示例](#请求示例)
8. [错误码与排查](#错误码与排查)

## 简介

启动器不在游戏内直接调用大模型，而是由 Rust 侧 `src-tauri/src/ai.rs` 提供两个方向的 HTTP 交互：

- **模组 → 启动器**：`127.0.0.1:<随机端口>` 上的极简 HTTP 服务（`/hello`、`/observe`、`/chat`），用启动时注入的一次性 Bearer token 鉴权；
- **启动器 → 上游**：`reqwest` 向 DeepSeek / 智谱 GLM 等 OpenAI 兼容的 `/chat/completions` 发送标准 Chat Completions 请求。

后端不依赖 `json_schema` 或 assistant 预填充来获得结构化动作：动作由 Rust 规则 `plan_action` 解析玩家原话后与 LLM 回复一起返回给模组。

## 本地回环服务协议

### 鉴权与传输约束

- 监听地址：`127.0.0.1:0`（由系统分配端口），启动后通过 JVM 参数注入：
  - `-Daurora.ai.port=<port>`
  - `-Daurora.ai.token=<32 位十六进制随机 token>`
  - `-Daurora.ai.player=<玩家名>`
- 每个请求都必须带 `Authorization: Bearer <token>`；缺失或错误返回 `401 {"error":"unauthorized"}`。
- 传输为 `HTTP/1.1`，`Connection: close`，请求体超过 `256 KiB` 返回 `413`；服务停止中返回 `503`；未知路径返回 `404`。

### 路由一览

| 方法与路径 | 请求体 | 响应体 |
| --- | --- | --- |
| `POST /hello` | `{"player":"Steve","singleplayer":true}` | `{"greeting":"..."}` |
| `POST /observe` | `{"player":"Steve","position":"minecraft:overworld (x, y, z)","health":20,"eventsJson":"[{\"type\":\"聊天\",\"detail\":\"...\"}]"}` | `{"remark":"..."}`（无主动 remark 时为空串） |
| `POST /chat` | `{"player":"Steve","message":"帮我砍树收集4个木头"}` | `{"reply":"...","action":"collect","target":"log","count":4}` |

各模组在客户端线程收到响应后：

- `/hello` → 聊天栏显示 `greeting`；
- `/observe` → 若 `remark` 非空则显示；
- `/chat` → 先显示 `reply`，再在 `action != "none"` 时把小七动作交给服务端实体（单人 `CompanionServer.handleAction`，Fabric 经集成服务端，Forge 经动作包）。

### `/chat` 响应字段

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `reply` | string | LLM 的回复文本；LLM 不可用时为 `（小七联系不上思绪：...）` 等兜底文案 |
| `action` | string | `none / follow / stop / come / look / explore / pickup / collect / fight / craft / auto` |
| `target` | string | 动作目标：收集为 `log/stone/coal_ore/iron_ore/diamond_ore/dirt/sand`；合成为 `minecraft:<item>`；其余为空串 |
| `count` | number | 目标数量：`craft` 缺省 1，`collect`/`pickup` 缺省 4，夹在 `1..=64` |

## 上游 OpenAI 兼容请求

`chat_reply(app, player, instruction)` 组装请求：

```json
{
  "model": "glm-5.4",
  "messages": [
    { "role": "system", "content": "你叫小七，是 Aurora 启动器送给玩家Steve的游戏伙伴。……" },
    { "role": "user", "content": "玩家对你说：「帮我砍树收集4个木头」。系统已安排伙伴立刻执行动作「收集材料「log」x4」——请用一两句话回应并确认你正在做这件事，不要拒绝或推辞。" }
  ],
  "max_tokens": 300,
  "temperature": 0.8
}
```

- 请求头：`Authorization: Bearer <masked key>`，`Content-Type: application/json`；总超时 40 秒。
- 系统提示词内嵌最近 20 条玩家事件（`recent_events_text`），要求不超过三句话、不要代码块/列表，并说明自己可以通过玩家客户端帮忙收集材料/打怪/合成/自主游玩，但不能凭空给物品、改天气或传送。
- 响应解析：读取 `/choices/0/message/content`，去掉首尾空白；为空时回退为 `（小七想了想，没找到合适的词）`。
- 请求体不使用 `assistant` 预填充、不使用 `response_format/json_schema`，因此 DeepSeek 与智谱 BigModel 均可直接使用。

### 终结点与模型选择

`chat_endpoint(base_url)`：

1. 去掉末尾 `/`；若已以 `/chat/completions` 结尾 → 原样使用；
2. 否则若 URL 有非空路径（如 `https://api.deepseek.com/v1` 或 `https://open.bigmodel.cn/api/paas/v4`）→ 追加 `/chat/completions`；
3. 否则若是智谱主机（`bigmodel.cn`）→ 追加 `/api/paas/v4/chat/completions`；
4. 否则追加 `/v1/chat/completions`。

模型选择 `effective_model(settings)`：

- 设置项 `ai_model` 非空 → 使用用户填写的模型；
- 为空 → `default_model_for(base_url)`：智谱主机返回 `glm-5.4`，其他返回系统默认模型（如 `deepseek-chat`）。

## 智谱 BigModel 适配

- 预设按钮「智谱 GLM · 狐娘」将 Base URL 设为 `https://open.bigmodel.cn/api/paas/v4`，模型设为 `glm-5.4`。
- 预设按钮「DeepSeek」将 Base URL 设为 `https://api.deepseek.com`，模型设为 `deepseek-chat`。
- `is_zhipu_base` 通过主机名包含 `bigmodel.cn` 判断（含 `open.bigmodel.cn`）。
- 界面说明中明确：智谱接口为 OpenAI 兼容 `/chat/completions`，支持 Bearer API Key；默认模型 `glm-5.4` 可在设置页覆盖。
- 智谱与 DeepSeek 的 Key 均由 Windows DPAPI 加密保存在本机，模组只拿到回环 token。

## 动作协议与解析

`plan_action(message)` 对 `message.to_lowercase()` 依次匹配：

1. `auto`：`自己玩 / 自己去玩 / 自行 / 自动 / 挂机 / 自由活动 / 随便玩 / auto / free play`
2. `stop`：`停下 / 停止 / 待命 / 别动 / 别跟 / stop / stay / wait`
3. `follow`：`跟随 / 跟着 / 跟上 / follow`
4. `come`：`过来 / come here / come`
5. `look`：`看我 / look`
6. `craft`：`合成 / 制作 / 做一把 / 做一个 / 做一点 / 做点 / 做个 / craft / make a`
   - `target`：显式 `minecraft:<id>` 优先；否则匹配 `CRAFT_TARGETS`：
     | 关键词 | 物品 ID |
     | --- | --- |
     | 木棍 / stick | `minecraft:stick` |
     | 木板 / planks | `minecraft:oak_planks` |
     | 工作台 / crafting_table | `minecraft:crafting_table` |
     | 木镐 / 石镐 / 铁镐 | `minecraft:wooden_pickaxe` / `stone_pickaxe` / `iron_pickaxe` |
     | 木剑 / 石剑 | `minecraft:wooden_sword` / `stone_sword` |
     | 木斧 / 石斧 | `minecraft:wooden_axe` / `stone_axe` |
     | 木锹 / 石锹 | `minecraft:wooden_shovel` / `stone_shovel` |
     | 火把 / 箱子 / 熔炉 | `minecraft:torch` / `chest` / `furnace` |
   - 未识别出目标物品 → 返回 `none`（仅聊天）。
7. `fight`：`打怪 / 攻击 / 战斗 / 杀怪 / 打僵尸 / 怪物 / fight / attack / kill`
8. `explore`：`探索 / 逛逛 / 转转 / 四处看看 / 探险 / explore / wander`（在 `come` 之后、`look` 之前）
9. `pickup`：`拾取 / 捡起 / 捡东西 / 捡物品 / 捡掉落 / 收集物品 / 收集掉落 / pickup / pick up`
10. `collect`：`收集 / 采集 / 砍树 / 砍木头 / 挖矿 / 挖石头 / 挖方块 / collect / gather / mine`
   - `target` 匹配 `COLLECT_TARGETS`：
     | 关键词 | 目标 kind |
     | --- | --- |
     | 原木 / 木头 / 砍树 / log / wood | `log` |
     | 圆石 / 石头 / stone | `stone` |
     | 煤矿 / 煤炭 / 煤 / coal | `coal_ore` |
     | 铁矿 / 铁 / iron | `iron_ore` |
     | 钻石 / diamond | `diamond_ore` |
     | 泥土 / 土 / dirt | `dirt` |
     | 沙子 / 沙 / sand | `sand` |
9. 其余 → `none`。

`first_number` 提取消息中的第一个连续数字（如「做4个火把」→ 4）并夹在 `1..=64`；`explicit_item_id` 在消息中查找 `minecraft:` 后合法的 `[a-z0-9_./-]` 字符。`AiAction::describe()` 生成用于系统指令的中文动作描述，例如 `收集材料「log」x4`、`合成物品「minecraft:stone_pickaxe」x1`。

## 观察事件与玩家记忆

- 模组每 400 tick（约 20 秒）把缓冲事件（聊天、系统消息、死亡、受伤、维度切换）组装为 `eventsJson` 字符串 POST `/observe`。
- 启动器按玩家名哈希存入 `<数据目录>/ai/memory/<hash>.json`，结构为 `{"events":[{"type":"...","detail":"..."}], "last_remark":<unix秒>}`；事件上限 `60` 条。
- 仅当本次新增有效事件 ≥ 3 且距上次 remark ≥ 240 秒时，才调用 LLM 生成不超过 25 字的主动 `remark` 并在聊天栏显示。

## 请求示例

### 本地 `/chat`

```bash
curl -s http://127.0.0.1:<port>/chat \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"player":"Steve","message":"帮我砍树收集4个木头"}'
```

```json
{
  "reply": "好，我这就去砍树，稍等一下。",
  "action": "collect",
  "target": "log",
  "count": 4
}
```

### 本地 `/hello`

```bash
curl -s http://127.0.0.1:<port>/hello \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"player":"Steve","singleplayer":true}'
```

```json
{ "greeting": "哟，回来啦！今天想先去挖矿还是砍树？" }
```

### 上游智谱请求

```bash
curl -s https://open.bigmodel.cn/api/paas/v4/chat/completions \
  -H "Authorization: Bearer $ZHIPU_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "glm-5.4",
    "messages": [
      {"role":"system","content":"你叫小七……"},
      {"role":"user","content":"玩家对你说：「在吗」。"}
    ],
    "max_tokens": 300,
    "temperature": 0.8
  }'
```

## 错误码与排查

| 现象 | 原因 | 处理 |
| --- | --- | --- |
| 模组完全沉默 | 启动器未注入 `-Daurora.ai.port/token`（未通过启动器启动或 AI 关闭） | 在启动器设置开启 AI 后由启动器启动游戏 |
| 本地 HTTP 401 | 模组持有旧 token（启动器重开服务换了 token） | 重启游戏重新注入 |
| `还没有配置 AI 接口密钥` | DPAPI 中 Key 为空 | 在设置 → AI 伙伴填写 Key |
| 上游 HTTP 401/403 | Key 无效或与所选服务商不匹配（智谱 Key 填到 DeepSeek 等） | 点预设按钮切换服务商后重填 Key，或用设置页测试 |
| 返回 `HTTP 4xx：...` | 上游错误信息原样返回（模型名、额度、参数） | 检查模型名（智谱 `glm-5.4`、DeepSeek `deepseek-chat`）与余额 |
| 回复正常但小七不干活 | 模组为旧版（客户端幽灵/无服务端实体）、启动器未返回 `action`，或小七处于 `stop` 模式 | 更新启动器与模组 jar；说「过来」触发 `come` 传送；让启动器重新解析探索/拾取指令 |
