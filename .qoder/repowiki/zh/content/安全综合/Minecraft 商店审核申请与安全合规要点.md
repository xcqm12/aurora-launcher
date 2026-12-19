# Minecraft 商店（MCE Store）审核申请与安全合规要点

<cite>
**本文引用的仓库文件**   
- [docs/mce-review-application.md](file://docs/mce-review-application.md)
- [README.md](file://README.md)
- [package.json](file://package.json)
- [src-tauri/Cargo.toml](file://src-tauri/Cargo.toml)
- [src-tauri/tauri.conf.json](file://src-tauri/tauri.conf.json)
- [src-tauri/capabilities/default.json](file://src-tauri/capabilities/default.json)
- [src-tauri/src/auth.rs](file://src-tauri/src/auth.rs)
- [src-tauri/src/yggdrasil.rs](file://src-tauri/src/yggdrasil.rs)
- [src-tauri/src/update.rs](file://src-tauri/src/update.rs)
- [src-tauri/src/moddb.rs](file://src-tauri/src/moddb.rs)
- [moddb/README.md](file://moddb/README.md)
</cite>

## 目录

1. [文档目标与适用对象](#文档目标与适用对象)
2. [核心结论：Aurora Launcher 的审核现状](#核心结论aurora-launcher-的审核现状)
3. [应用功能描述](#应用功能描述)
4. [截图与演示材料要求](#截图与演示材料要求)
5. [隐私声明与数据存储说明](#隐私声明与数据存储说明)
6. [第三方服务接入披露清单](#第三方服务接入披露清单)
7. [微软账号认证与商店关联路径](#微软账号认证与商店关联路径)
8. [下载源、更新机制与二进制完整性](#下载源更新机制与二进制完整性)
9. [Mojang 商店登录与 XSTS 安全关注点](#mojang-商店登录与-xsts-安全关注点)
10. [合规检查清单](#合规检查清单)
11. [常见拒审原因及修改建议](#常见拒审原因及修改建议)
12. [可直接填写的审核材料清单模板](#可直接填写的审核材料清单模板)
13. [常见问题排查](#常见问题排查)
14. [结论](#结论)

---

## 文档目标与适用对象

本文面向准备向 Mojang / Minecraft Marketplace 提交应用或更新审核的 Aurora Launcher 维护者，也适用于任何希望在 Minecraft 商店生态中合规分发客户端工具的项目。内容以仓库中的 `docs/mce-review-application.md` 为核心依据，并结合 Aurora Launcher 的真实实现，梳理：

- 审核所需的应用信息；
- 微软账号登录、LittleSkin、GitHub Releases、Modrinth / CurseForge 等第三方的正确披露方式；
- Mojang 对设备码流程、下载源溯源、未知二进制执行和加密存储的实际关注点；
- README、MIT 许可证、更新来源唯一性与离线模式的合规边界；
- 审核常用拒审原因、修复方向，以及一份可编辑提交模板。

本文不替代 Microsoft Entra ID 注册页面、Azure 门户文档或 Mojang 帮助中心的最新条款。若官方入口发生变化，应以其当前公开指引为准。

**章节来源**
- [docs/mce-review-application.md:1-20](file://docs/mce-review-application.md#L1-L20)

---

## 核心结论：Aurora Launcher 的审核现状

### 已通过的基础能力

Aurora Launcher 在 `docs/mce-review-application.md` 中记录了明确的审核状态：自有 Azure 应用 `aurora-launcher` 的 Client ID 已进入 Mojang 应用允许列表。Mojang Enforcement 邮件确认该批次未发现封禁或拦截结果，并明确这类团队只处理 appID 白名单申请，不负责一般性 API 故障排查。

仓库中用于默认值的内置 Client ID 正是该已通过身份标识。它本身不是敏感凭据，因此可作为启动器默认值使用；用户仍可通过设置页或环境变量 `AURORA_MS_CLIENT_ID` 覆盖。

**重要边界：**

- 通过 Microsoft OAuth / XSTS 不一定代表已通过 Mojang 商店相关审批；
- 真正验证是否进入白名单，需要一次完整的设备码 → Xbox → XSTS → `login_with_xbox` → `/minecraft/profile` 流程；
- 任意一步返回 `Invalid app registration`、账户无 Java 版档案、或其他错误时，都说明当前申请未完全满足要求。

```mermaid
flowchart TD
    Start["开始微软登录"] --> DeviceCode["请求 Microsoft 设备码"]
    DeviceCode --> DeviceOk{"设备码请求成功？"}
    DeviceOk -->|否| FixConfig["检查 Client ID、账户类型<br/>公共客户端流与重定向地址"]
    DeviceOk -->|是| Browser["用户在浏览器完成授权"]
    Browser --> Xbox["换取 Xbox 令牌"]
    Xbox --> XSTS["换取 XSTS 令牌"]
    XSTS --> LoginXbox["调用 login_with_xbox"]
    LoginXbox --> Profile["读取 /entitlements/mcstore 与 /minecraft/profile"]
    Profile --> Success["本地使用令牌启动游戏"]
    Profile --> Fail["根据具体 HTTP 状态提示未过审或缺少许可证"]
    FixConfig --> DeviceCode
```

**图表来源**
- [src-tauri/src/auth.rs:470-530](file://src-tauri/src/auth.rs#L470-L530)
- [src-tauri/src/auth.rs:800-880](file://src-tauri/src/auth.rs#L800-L880)
- [docs/mce-review-application.md:85-108](file://docs/mce-review-application.md#L85-L108)

**章节来源**
- [docs/mce-review-application.md:1-20](file://docs/mce-review-application.md#L1-L20)
- [src-tauri/src/auth.rs:560-620](file://src-tauri/src/auth.rs#L560-L620)

---

## 应用功能描述

Aurora Launcher 是一个优先面向 Windows 的 Minecraft Java 版桌面启动器。对外宣传和功能范围已在仓库 README 中集中说明，适合直接作为 Mojang 审核所需的“这个程序做什么”的权威来源。

从合规角度看，以下描述必须清晰、完整且不得暗示未经授权的服务器端行为：

| 功能维度 | 本项目实际行为 | 审核需确认的信息 |
| --- | --- | --- |
| 启动位置 | 在本机管理独立实例、加载器与游戏文件 | 是否为纯本地桌面程序，不存在静默后台服务 |
| 正版登录 | 使用自有 Azure 应用进行微软设备码登录 | Client ID 归属、是否已申请并处于白名单 |
| 外置登录 | LittleSkin 走 Yggdrasil 密码 + 设备码流程 | OAuth 回调地址是否由服务商控制 |
| 离线模式 | 基于用户名生成本地 UUID 后直接启动 | 不与 Minecraft Online 会话混用 |
| 资源安装 | Modrinth 与 CurseForge 搜索并下载模组 | 下载地址可溯源、文件可校验 |
| 版本更新 | 检查 GitHub Release 并下载安装包 | 不自动运行安装器，仅下载到本地等待确认 |
| 数据保存 | 令牌经 DPAPI 加密保存在本机数据目录 | 不将凭据发送到未声明的第三方后端 |

其中，“真正的游戏启动与加载器自动安装、微软正版登录、LittleSkin / 离线登录、模组资源搜索与安装、在线更新”，以及“MIT 开源”等关键事实，均来自项目主说明；这些也是审核人员判断应用定位的主要依据。

**章节来源**
- [README.md:1-10](file://README.md#L1-L10)
- [README.md:22-52](file://README.md#L22-L52)
- [README.md:96-105](file://README.md#L96-L105)

---

## 截图与演示材料要求

`docs/mce-review-application.md` 明确指出，提交审核时应提供“可复现的登录演示”。结合项目实际情况，建议至少包含以下材料：

| 材料 | 说明 | 用途 |
| --- | --- | --- |
| 应用名称与版本号 | 与构建版本、Release 名称一致 | 防止“无法对应到真实发行物” |
| 下载地址 | 指向 GitHub Release 或统一分发页 | 保证审核者可自行下载同一产物 |
| 微软登录录屏 | 点击微软登录、复制设备码、浏览器完成授权、进入 Minecraft | 证明设备码流程可完整跑通 |
| 商店与档案页面 | 显示 Microsoft Store 链接或 `/minecraft/profile` 正常结果 | 说明应用确实在访问官方路径 |
| 失败场景图 | 如未过审时的错误界面 | 避免让审核者误以为产品隐藏错误 |
| 隐私政策链接 | GitHub README、GitHub Pages 或网站页面 | 符合 Azure 应用品牌属性要求 |
| 联系方式 | 稳定邮箱 | Mojang/Microsoft 可能据此补充问询 |

当前仓库 README 已自带总览、资源发现、音乐舱、在线更新等截图路径，可作为基础素材；但登录演示图需要单独录制，因为这是 Microsoft 与 Mojang 共同关注的交互链路。

此外，README 提供的更新记录文档链接也应当保持可用。审核方很可能把 `RELEASE_NOTES.md` 中的更新历史视为发布透明度的一部分。

**章节来源**
- [docs/mce-review-application.md:37-46](file://docs/mce-review-application.md#L37-L46)
- [README.md:11-20](file://README.md#L11-L20)
- [README.md:22-30](file://README.md#L22-L30)
- [README.md:72-78](file://README.md#L72-L78)

---

## 隐私声明与数据存储说明

### 本项目的数据处理边界

Aurora Launcher 的隐私边界可以归纳为一条清楚的主线：**凭证留在本机，网络访问指向声明接口，没有私有后端收集用户数据。**

具体表现为：

- 账户令牌存储在本地数据目录中，Windows 平台使用 DPAPI 加密，非 Windows 平台退化为 base64 编码。
- 密码不落入磁盘持久化结构；Yggdrasil 登录通过 API 请求获取后续 token，而不是简单把原始密码写入账户数据库。
- 账户列表以临时 JSON 先写再原子替换，减少部分写入导致数据损坏的概率。
- 所有令牌最终只在本地用于启动游戏或服务端声明，没有“上传到自有服务端”的流程。
- AI 伙伴（支持 DeepSeek / 智谱 GLM 等 OpenAI 兼容接口）的 Key 同样以 DPAPI 加密存储在本机；游戏内模组只能拿到回环端口与一次性 token。伙伴的收集/打怪/合成/自主游玩动作只在玩家发出指令后，通过玩家自己的客户端输入与数据包模拟执行，不修改服务端或绕过游戏规则；README 免责声明第 5 条已提示遵守目标服务器规则并自行承担使用风险。

README 免责声明第 6 条已经把这条规则表述成用户可见承诺。审核材料中的数据处理段落应与这条承诺保持一致：如果未来增加崩溃上报、遥测、统计或私有服务，必须在提交前改写并重新审核。

```mermaid
flowchart LR
    User["用户输入邮箱、密码<br/>或选择微软登录"] --> Auth["本地发起认证请求"]
    Auth --> LocalToken["本地账户目录"]
    LocalToken --> Enc["DPAPI / 编码加密"]
    Enc --> Disk["用户本机磁盘"]
    LocalToken --> Launch["解析为启动参数"]
    Launch --> Game["Minecraft 进程"]
```

**图表来源**
- [src-tauri/src/auth.rs:255-295](file://src-tauri/src/auth.rs#L255-L295)
- [src-tauri/src/auth.rs:300-340](file://src-tauri/src/auth.rs#L300-L340)
- [README.md:97-105](file://README.md#L97-L105)

### 隐私材料的最低要求

| 必填项 | 建议写法 |
| --- | --- |
| 应用目的 | 说明它是本地启动器，不是 Minecraft 服务的运营方 |
| 收集的数据 | 只写进入程序的凭据、用户名、UUID 和本机会话令牌 |
| 存储位置 | 明确写出“本机数据目录”，不要模糊写成“系统”或“本地配置” |
| 加密方式 | 说明 Windows 使用 DPAPI，跨平台行为也要如实说明 |
| 是否上传 | 若无自建服务端，要强调“不发送、不采集、不上传” |
| 第三方依赖 | 列出 Microsoft、Xbox Live、Mojang Services、LittleSkin、Modrinth、CurseForge 等 |
| 数据删除 | 支持移除账户后删除本地记录 |
| 联系方式 | 给出维护者邮箱 |

**章节来源**
- [docs/mce-review-application.md:47-60](file://docs/mce-review-application.md#L47-L60)
- [src-tauri/src/auth.rs:255-340](file://src-tauri/src/auth.rs#L255-L340)
- [README.md:96-105](file://README.md#L96-L105)

---

## 第三方服务接入披露清单

### 已声明的主要外部服务

| 服务 | 接入方式 | 合规披露要点 |
| --- | --- | --- |
| Microsoft / Xbox Live | Azure 应用设备码登录、`login.microsoftonline.com`、XSTS、Mojang Services | Client ID 必须是自有应用；不能冒用其他启动器 |
| Mojang Services | `/minecraft/profile`、商店权限检查 | 未过审可能返回 403，需要在 UI 明确提示 |
| LittleSkin | Yggdrasil 默认服务地址、OpenID 设备码流 | 回调由官方域承担，不允许使用 http |
| MCIM | 中文搜索与 Modrinth / CurseForge 翻译索引 | 仅索引映射，不托管游戏文件或代码包 |
| Modrinth | 元数据与文件公开来源 | 下载地址应在搜索结果中可点击查看 |
| CurseForge | 搜索、导入与校验安装 | 需要有效的 API Key，搜索结果无效时应整体拒绝 |
| GitHub Releases | 安装包与 `SHA256SUMS.txt` | 更新下载必须与源码 Release 严格绑定 |
| BMCLAPI | 可选镜像加速源 | 应注明这是镜像，不是官方唯一来源 |
| EasyTier | 去中心化虚拟组网 | 实验功能，存在被反作弊判定的风险 |
| 网易云 / QQ 音乐、LRCLIB | 歌单与歌词来源 | 属于音频辅助能力，不属于 Minecraft 认证链 |
| MC百科 | 中文名库数据来源 | 数据版权归属 MC百科，仅用于搜索 |

### 微软账号登录域

本项目所有 Microsoft 登录请求都发到 `https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode` 及其对应 token 端点。浏览器授权页会回到官方重定向地址。这是审核中最容易判定是否“合法引导至官方域名”的一环。

审查时可重点关注：

- 设备码 URL 是否为 Microsoft 官方地址；
- 用户是否必须经过浏览器完成授权；
- 是否存在跳转到非官方域名下载脚本的行为；
- 错误信息不会伪造出“认证成功”的假状态；
- 未过审时应回退到明确错误，而非继续尝试连接。

### LittleSkin 与 Yggdrasil

`yggdrasil.rs` 把默认 Yggdrasil 服务指向 `https://littleskin.cn/api/yggdrasil/`。代码实现了较严格的输入校验：

- 不接受明文 http；
- 强制 https；
- 要求有 host；
- 校验响应中是否存在 `meta.serverName`，否则报错“不是 authlib-injector 服务器”；
- 元数据限制大小为 512 KiB，解码为 UTF-8 JSON，否则拒绝。

这降低了把恶意 Yggdrasil 服务伪装成 LittleSkin 的风险，但仍应向用户提供自定义服务器时的风险说明。

```mermaid
sequenceDiagram
    participant 用户 as "用户"
    participant 启动器 as "Aurora Launcher"
    participant Microsoft as "Microsoft 登录端点"
    participant Xbox as "Xbox/XSTS 服务"
    participant Mojang as "Mojang 认证服务"

    用户->>启动器: "点击微软登录"
    启动器->>Microsoft: "设备码请求"
    Microsoft-->>启动器: "device_code、user_code、verification_uri"
    启动器-->>用户: "展示设备码与浏览器链接"
    用户->>Microsoft: "在浏览器授权"
    启动器->>Microsoft: "轮询令牌"
    启动器->>Xbox: "换取 Xbox 令牌"
    启动器->>Mojan: "登录 Xbox 并检查商店与档案"
    Mojang-->>启动器: "返回商店访问态或错误"
```

**图表来源**
- [src-tauri/src/auth.rs:470-530](file://src-tauri/src/auth.rs#L470-L530)
- [src-tauri/src/yggdrasil.rs:10-25](file://src-tauri/src/yggdrasil.rs#L10-L25)
- [src-tauri/src/yggdrasil.rs:110-150](file://src-tauri/src/yggdrasil.rs#L110-L150)

**章节来源**
- [src-tauri/src/auth.rs:470-530](file://src-tauri/src/auth.rs#L470-L530)
- [src-tauri/src/yggdrasil.rs:10-25](file://src-tauri/src/yggdrasil.rs#L10-L25)
- [src-tauri/src/yggdrasil.rs:110-150](file://src-tauri/src/yggdrasil.rs#L110-L150)
- [README.md:88-95](file://README.md#L88-L95)

---

## 微软账号认证与商店关联路径

### 完整认证链路

从代码视角看，商店相关逻辑并不是一段独立的“商店购买窗口”，而是围绕 `login_with_xbox`、`/entitlements/mcstore` 和 `/minecraft/profile` 的身份检查展开：

1. 启动器向 Microsoft 设备码端点申请设备码。
2. 用户打开浏览器完成授权。
3. 启动器轮询 token。
4. 成功后再换取 Xbox 令牌与 XSTS 令牌。
5. 随后调用 Mojang 服务获取 Minecraft 访问令牌。
6. 最后检查 `mcstore` 商店权限与 `/minecraft/profile` 账户档案。
7. 任何阶段失败都会在本地产生可读错误。

这说明商店访问权限不是“拿到 Microsoft Token 就自动拥有”，还需要 Mojang 对应用注册信息和账户许可进行二次校验。

### 审核关键问题对照表

| 审核关注点 | 当前实现 | 是否需要额外修改 |
| --- | --- | --- |
| 是否引导到官方域名 | 设备码与 token 端点在 `login.microsoftonline.com` | 不需要，但禁止将来硬编码非官方别名 |
| 是否可复现 | 内置已过审 Client ID 可直接测试 | 保留自建 Client ID 替换能力 |
| 未过审是否有明确提示 | 代码按错误码生成本地提示 | 界面应继续使用明确错误状态，不要包装成成功 |
| 是否访问商店接口 | 应用文档指出会调用 `/entitlements/mcstore` | 提交时必须写明用途 |
| 本地数据是否加密 | Windows 使用 DPAPI | 非 Windows 回退行为需在隐私页说明 |
| 是否上传凭据 | 账户文件仅落盘 | 新增任何上传都要提前改文案 |
| 是否静默下载未知二进制 | 安装包校验 SHA256，且不自动运行安装器 | 新增更新通道必须保持校验 |
| 第三方文件是否可信 | 模组来源与下载链可查 | 需保留文件名、来源链接与哈希 |

**章节来源**
- [docs/mce-review-application.md:47-60](file://docs/mce-review-application.md#L47-L60)
- [src-tauri/src/auth.rs:470-530](file://src-tauri/src/auth.rs#L470-L530)
- [src-tauri/src/auth.rs:780-880](file://src-tauri/src/auth.rs#L780-L880)

---

## 下载源、更新机制与二进制完整性

### 启动器安装包更新

更新模块的检查端点是固定的 GitHub Releases API，最新版本号与资产来自同一个仓库 Release；更新文件下载到应用的 `updates` 目录，并解析同包附带的 `SHA256SUMS.txt`。版本号比较按四段语义字段逐位计算，因此 `0.7.1.8` 与 CI 注入的 `AURORA_BUILD_VERSION` 能够可靠比对。

README 中的承诺是合规的重要基础：**在线更新只比对版本、下载与本机变体一致的包、校验 SHA256、让用户决定是否安装，不自动静默执行安装器。**

需要注意的细节：

| 控制点 | 行为 | 审核意义 |
| --- | --- | --- |
| 更新 API | GitHub Releases API | 来源可追溯到具体 Release tag |
| 安装包匹配 | 标准版与锁区版分别筛选资产 | 防止跨变体误装 |
| 完整性校验 | 使用 `SHA256SUMS.txt` | 可发现篡改或下载损坏 |
| 执行时机 | 下载完不立即运行安装器 | 降低未知二进制静默执行风险 |
| 便携版更新 | 手动替换 | 避免绕过安装器校验 |
| 更新正文 | 使用 Release body | 与 `RELEASE_NOTES.md` 同源 |

### 第三方资源与名字库

模组与名字库是另一类动态文件来源，它们与“启动器本体更新”不同，因此审核时需要分开说明：

- 模组元数据和安装包来自 Modrinth 或 CurseForge；
- 中文搜索还依赖 MCIM 翻译索引；
- 中文精准匹配数据库由多路源兜底，首选为自建同步服务和分发站镜像，其次为 jsDelivr 快照、Release 资产与旧静态地址；
- 数据库最大长度、解压失败、空内容都会直接放弃精准匹配，而普通搜索仍可继续；
- 数据过期周期为 14 天，旧缓存会在 schema 变化或超期后被替换。

这套“主源 + 镜像 + Release 快照 + jsDelivr”的设计，是为了提高可用性，但同时也意味着发布材料中应该说明：**模组文件最终来源仍是 Modrinth 或 CurseForge 的公开下载地址，本项目只做搜索索引和多源拉取**。

```mermaid
flowchart TD
    Search["用户中文搜索"] --> Mirror["MCIM 镜像 / 代理"]
    Search --> Modrinth["Modrinth 公开 API"]
    Mirror --> Result["组合搜索结果"]
    Modrinth --> Result
    Result --> Select["用户选择模组"]
    Select --> Download["从 Modrinth 或 CurseForge 下载"]
    Download --> Verify["校验哈希"]
    Verify --> Instance["复制到实例目录"]
```

**图表来源**
- [src-tauri/src/moddb.rs:18-35](file://src-tauri/src/moddb.rs#L18-L35)
- [src-tauri/src/moddb.rs:160-210](file://src-tauri/src/moddb.rs#L160-L210)
- [moddb/README.md:1-17](file://moddb/README.md#L1-L17)
- [src-tauri/src/update.rs:1-40](file://src-tauri/src/update.rs#L1-L40)

**章节来源**
- [src-tauri/src/update.rs:1-40](file://src-tauri/src/update.rs#L1-L40)
- [src-tauri/src/update.rs:180-260](file://src-tauri/src/update.rs#L180-L260)
- [src-tauri/src/moddb.rs:18-35](file://src-tauri/src/moddb.rs#L18-L35)
- [src-tauri/src/moddb.rs:160-210](file://src-tauri/src/moddb.rs#L160-L210)
- [moddb/README.md:1-17](file://moddb/README.md#L1-L17)
- [README.md:60-78](file://README.md#L60-L78)

---

## Mojang 商店登录与 XSTS 安全关注点

### 为什么 `invalid_scope` 和“搜不到权限”都是可控现象

`docs/mce-review-application.md` 已经解释得很清楚：`XboxLive.signin` 和 `offline_access` 是 OAuth scope，不是 Azure 门户中可勾选的资源权限。Mojang 的服务按请求中的 scope 动态授权。因此不应为了“看起来配齐权限”而添加 Microsoft Graph 的 `User.Read` 等无关权限。

审核人员通常也会问：“你们的程序有没有索要多余权限？” 回答应该是：

- 设备码请求中的 scope 仅为 `XboxLive.signin` 与 `offline_access`；
- 不使用客户端密钥；
- 不在用户不知情的情况下扩展权限；
- 不读取与 Minecraft 登录无关的文件或系统数据。

Tauri capability 当前只开放 `core:default`、`core:event:default` 与 `opener:default`，没有显式开启高权限文件系统命令，这有助于证明启动器不是“随便能执行任意系统命令”的通用 shell。

### 是否存在静默执行未知二进制

判断这一点的标准不是“是否启动了子进程”，而是：

1. 二进制来源是否固定；
2. 是否通过 Release tag 或签名产物引入；
3. 下载完成后是否做哈希校验；
4. 用户能否看到即将执行的内容；
5. 更新或安装过程是否会跳过确认。

Aurora Launcher 的更新流程符合“下载 → 校验 → 用户确认”的基本模型；安装器就地覆盖旧版本时会沿用原安装位置，这一点应在隐私声明中解释清楚，避免让用户误解为“偷偷重装其他软件”。

游戏加载器安装同样是按需进行的，并与已知加载器清单对应。打包产物还附带代码签名证书与 `SHA256SUMS.txt`，虽然目前是自签名而非公共信任，但它提供了可核对的完整性证据。

```mermaid
flowchart TD
    Tag["推送 v* tag"] --> CI["CI 构建两种变体"]
    CI --> Sign["代码签名"]
    Sign --> Sum["生成 SHA256SUMS.txt"]
    Sum --> Release["发布到 GitHub Release"]
    Release --> UpdateCheck["启动器检查 GitHub Release"]
    UpdateCheck --> Compare["比较四段版本"]
    Compare --> Download["下载匹配资产的包"]
    Download --> Hash["校验 SHA256"]
    Hash --> Confirm["由用户确认安装"]
    Confirm --> Install["安装器原地覆盖"]
```

**图表来源**
- [README.md:72-78](file://README.md#L72-L78)
- [src-tauri/src/update.rs:1-40](file://src-tauri/src/update.rs#L1-L40)
- [src-tauri/capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)

**章节来源**
- [docs/mce-review-application.md:47-60](file://docs/mce-review-application.md#L47-L60)
- [src-tauri/src/auth.rs:470-530](file://src-tauri/src/auth.rs#L470-L530)
- [src-tauri/capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [README.md:60-78](file://README.md#L60-L78)

---

## 合规检查清单

以下为可在提交 MCE Store 审核前逐项打勾的检查表。每一项都应能对应到仓库中的实际行为，不能只在申请文案里写一遍而实现不符。

### A. 应用基本信息

| 编号 | 检查项 | 预期结果 | 对应文件 |
| --- | --- | --- | --- |
| A1 | 应用名称 | 与 Azure 应用名、安装包名、Release 内容一致 | `src-tauri/tauri.conf.json` |
| A2 | 应用标识 | Tauri `identifier` 与产品信息一致 | `src-tauri/tauri.conf.json` |
| A3 | 版本号 | package、Cargo、tauri 配置三处语义一致 | `package.json`、`src-tauri/Cargo.toml` |
| A4 | 发布者名称 | 与审核模板中的 Publisher 一致 | `docs/mce-review-application.md` |
| A5 | 官网仓库链接 | README 与申请模板一致 | `README.md` |
| A6 | 隐私政策链接 | 可从 Azure 应用“隐私声明”直达 | `docs/mce-review-application.md` |
| A7 | 联系邮箱 | 审核期间可回复 | `docs/mce-review-application.md` |

### B. 微软登录与 Mojang 准入

| 编号 | 检查项 | 预期结果 | 对应文件 |
| --- | --- | --- | --- |
| B1 | Client ID 归自己所有 | 不抄 PCL2、HMCL 或其他启动器 ID | `docs/mce-review-application.md` |
| B2 | 账户类型 | 支持组织目录及个人 Microsoft 账户 | `docs/mce-review-application.md` |
| B3 | 重定向 URI | 填 `https://www.microsoft.com/link` | `docs/mce-review-application.md` |
| B4 | 公共客户端流 | 开启 | `docs/mce-review-application.md` |
| B5 | 不添加无关权限 | 不盲目加 Microsoft Graph 权限 | `docs/mce-review-application.md` |
| B6 | 登录端点 | 发到 `login.microsoftonline.com` | `src-tauri/src/auth.rs` |
| B7 | scope | 仅为 `XboxLive.signin offline_access` | `src-tauri/src/auth.rs` |
| B8 | 未过审提示 | 出现 403/404 时有明确失败状态 | `src-tauri/src/auth.rs` |
| B9 | 商店 API | 写明检查 `mcstore` 与 `/minecraft/profile` | `docs/mce-review-application.md` |
| B10 | 可替换 Client ID | 支持设置页、环境变量、构建注入 | `src-tauri/src/auth.rs` |

### C. 数据与隐私

| 编号 | 检查项 | 预期结果 | 对应文件 |
| --- | --- | --- | --- |
| C1 | 令牌落盘位置 | 用户本地数据目录 | `src-tauri/src/auth.rs` |
| C2 | 存储加密 | Windows 使用 DPAPI | `src-tauri/src/auth.rs` |
| C3 | 密码不落盘 | 仅通过 API 交换 token | `README.md` |
| C4 | 不上传账户数据 | 无私有后端采集 | `README.md` |
| C5 | 离线 UUID | 与 Java 算法一致 | `src-tauri/src/auth.rs` |
| C6 | 账户增删 | 可列举、切换、删除 | `src-tauri/src/auth.rs` |
| C7 | 隐私政策 | 公开可访问 | `docs/mce-review-application.md` |

### D. 下载与更新

| 编号 | 检查项 | 预期结果 | 对应文件 |
| --- | --- | --- | --- |
| D1 | 主更新源唯一 | 使用 GitHub Releases | `src-tauri/src/update.rs` |
| D2 | 哈希校验 | 使用 `SHA256SUMS.txt` | `src-tauri/src/update.rs` |
| D3 | 不自动运行安装器 | 用户确认后安装 | `README.md` |
| D4 | 变体匹配 | standard 与 cn-restricted 分开 | `src-tauri/src/update.rs` |
| D5 | 构建版本注入 | 使用 `AURORA_BUILD_VERSION` | `README.md` |
| D6 | 模组来源可溯源 | 指向 Modrinth / CurseForge | `src-tauri/src/moddb.rs` |
| D7 | 中文库多源兜底 | 失败时退回上一级缓存 | `src-tauri/src/moddb.rs` |
| D8 | 代码签名与哈希 | Release 附带签名文件和总和 | `README.md` |

### E. README、许可证与离线模式

| 编号 | 检查项 | 预期结果 | 对应文件 |
| --- | --- | --- | --- |
| E1 | 免责声明 | 写明非 Mojang/Microsoft 官方产品 | `README.md` |
| E2 | 不分发游戏本体 | 仅从官方源或公开镜像下载 | `README.md` |
| E3 | MIT 许可证 | Cargo crate 声明 MIT | `src-tauri/Cargo.toml` |
| E4 | 第三方服务责任 | 由提供方负责可用性 | `README.md` |
| E5 | 联机风险提示 | 实验功能与封号风险 | `README.md` |
| E6 | 离线模式 | 无需微软登录也可创建本地账户 | `src-tauri/src/auth.rs` |
| E7 | 更新记录 | README 与 Release 正文同源 | `README.md` |

**章节来源**
- [docs/mce-review-application.md:37-108](file://docs/mce-review-application.md#L37-L108)
- [src-tauri/src/auth.rs:255-340](file://src-tauri/src/auth.rs#L255-L340)
- [src-tauri/src/update.rs:1-40](file://src-tauri/src/update.rs#L1-L40)
- [src-tauri/src/moddb.rs:18-35](file://src-tauri/src/moddb.rs#L18-L35)
- [src-tauri/Cargo.toml:1-10](file://src-tauri/Cargo.toml#L1-L10)
- [README.md:60-105](file://README.md#L60-L105)

---

## 常见拒审原因及修改建议

### 最常见的问题

| 现象 | 根本原因 | 修改建议 |
| --- | --- | --- |
| Microsoft 返回 `AADSTS700016` | Client ID 不存在，或未包含个人账户 | 确认 Azure 应用中“受支持的账户类型”含个人消费者账户 |
| 返回 `AADSTS7000218` / `7000215` | 未启用公共客户端流或没有 Web 平台 | 添加 Web 平台并重定向到 `https://www.microsoft.com/link`，同时开启公共客户端 |
| 找不到 `XboxLive.signin` | 把运行时 scope 当成了门户权限 | 删除多余权限，改用请求中的 scope |
| `invalid_scope` | scope 拼写错误、租户不对、账户类型不对 | 恢复为 `XboxLive.signin offline_access` |
| `login_with_xbox` 返回 403 | 应用未进 Mojang 白名单或 Client ID 不一致 | 提交新应用，确保申请时使用的 Client ID 与正式发布相同 |
| `/minecraft/profile` 返回 404 | 账户缺少 Java 版档案，或应用未过审 | 先用离线模式验证功能，再单独排错商店链路 |
| 审核被拒 | 品牌信息不全、缺少隐私策略、无法复现登录 | 补全首页、徽标、隐私声明、联系方式和录屏 |

### 容易被忽略的拒绝理由

1. **使用别人的 Client ID。**
   这不只是“省事”，而是把自身应用伪装成别的程序。微软审核绑定的是应用注册信息，一旦被发现，不仅新应用过不了，还可能牵连被冒用的应用。

2. **只展示了“可以登录微软”，没有展示“商店路径失败时如何处理”。**
   审核方关心的是整个链路的可解释性。`Invalid app registration` 必须由界面表达为明确的失败状态。

3. **README 写有免责声明，但没有单独的隐私政策链接。**
   README 可作参考，但 Azure 应用的品牌属性通常需要独立页面，且页面中要明确“本启动器只在本机保存令牌”。

4. **更新了功能但没有更新申请文案。**
   只要新增统计、崩溃上报、私有后端或新的可执行文件下载渠道，就应改写 What the application does 和 Data handling 两个段落。

5. **更新来源不止一个。**
   GitHub Releases 作为单一权威版本源是可接受的；但分发站只应作为镜像或跳转入口，不能在语义上宣称“可以从任意镜像静默升级”。

### 修改优先级

- P0：修正登录端点、scope、账户类型、公共客户端流、隐私策略链接。
- P1：补齐商店失败提示、下载哈希校验、README 免责声明、许可证。
- P2：完善更新来源唯一性说明、离线模式说明、第三方服务披露。
- P3：整理多语言演示视频、常见问答和错误码帮助页。

**章节来源**
- [docs/mce-review-application.md:61-108](file://docs/mce-review-application.md#L61-L108)
- [src-tauri/src/auth.rs:800-936](file://src-tauri/src/auth.rs#L800-L936)

---

## 可直接填写的审核材料清单模板

以下结构可直接复制到审核表格、邮件或英文申请信中，并把 `<你的内容>` 替换为项目实际信息。

### 必填信息块

```text
Application name: <Aurora Launcher>
Client ID: <你自己申请并通过 Mojang 批准后的 Client ID>
Publisher: <个人或团队名称>
Website: <GitHub 仓库地址>
Privacy policy: <隐私政策页面地址>
Contact email: <审核可联系的邮箱>
```

### 应用描述

```text
What the application does:
<Aurora Launcher is a Windows desktop launcher for Minecraft: Java Edition...>
```

这段描述的重点是：

- 它是本地桌面启动器；
- 负责下载游戏与加载器、管理独立实例；
- 使用玩家的 Microsoft 账号启动本地游戏；
- 不提供并分发 Minecraft 游戏本体；
- 不扮演 Minecraft 服务端。

### 微软账号用途

```text
How Microsoft authentication is used:
<按照 docs/mce-review-application.md 的英文模板填写设备码流程、
scope、Xbox 令牌、XSTS、login_with_xbox、mcstore 与 profile。>
```

如需变更，请同时更新 README、设置页和帮助说明，三者应一致。

### 数据处理

```text
Data handling:
<Tokens are stored on the user's machine only, encrypted with Windows DPAPI.
Nothing is sent to our servers; the launcher has no backend.>
```

如果未来加入统计或崩溃上报，请改为：

```text
Data handling:
<本地保存本地账号与设置；可选上报仅包含 ...，不包含用户名、
访问令牌、实例内容或聊天记录；传输地址为 ...>
```

### 分发渠道

```text
Distribution:
Open source, distributed as signed Windows installers from GitHub Releases.
Source code: <你的源码仓库地址>
```

### 附件清单

提交审核时建议随文附上：

| 序号 | 附件 | 形式 |
| --- | --- | --- |
| 1 | 微软登录完整录屏 | MP4 或带时间戳截图序列 |
| 2 | 应用注册页面截图 | 显示账户类型与重定向地址 |
| 3 | README 隐私声明截图 | 显示隐私政策和免责声明 |
| 4 | Release 下载地址 | 可直接下载安装包 |
| 5 | 失败流程图截图 | 包括未过审的错误提示 |
| 6 | 版本与标签 | tag 与 Release body 的对应关系 |
| 7 | 哈希校验示例 | `SHA256SUMS.txt` 核验截图 |
| 8 | 第三方服务披露 | Modrinth、CurseForge、LittleSkin 接入说明 |

### 提交前自检表

- [ ] 所有链接能在提交当天访问；
- [ ] 录屏中的版本号与提交的 Release 一致；
- [ ] 申请中的 Client ID 与发行版编译注入值一致；
- [ ] 隐私政策覆盖了数据收集、存储、加密与第三方共享；
- [ ] README 免责声明未把 Aurora 写成 Mojang 产品；
- [ ] MIT 许可证在仓库根目录可用；
- [ ] 在线更新只对比 GitHub Release，并有 SHA256 校验；
- [ ] 离线模式可在断网状态下创建本地账户；
- [ ] 没有把其它启动器的 Client ID 内嵌发布；
- [ ] 未附加不明脚本或可执行更新插件。

**章节来源**
- [docs/mce-review-application.md:61-82](file://docs/mce-review-application.md#L61-L82)
- [README.md:96-105](file://README.md#L96-L105)
- [src-tauri/src/update.rs:180-260](file://src-tauri/src/update.rs#L180-L260)
- [src-tauri/src/auth.rs:560-620](file://src-tauri/src/auth.rs#L560-L620)

---

## 常见问题排查

### “验证 Client ID 成功，但真正登录失败”

此时应区分两层含义：

- 第一层是 Microsoft 是否接受设备和 scope；
- 第二层是 Mojang 是否把这个 Client ID 加入白名单。

`check_client_id` 只能证明设备码流程可用，不能证明 `login_with_xbox` 一定通过。真正的终审发生在完整登录链路上。

### “一直收到 invalid_grant 或已过期”

刷新流程会把 `invalid_grant` 或相关错误翻译成“微软登录凭据已过期，请重新登录”。这种情况一般是刷新令牌失效，应提示用户重新走一遍设备码登录，而不是不断重试刷新。

### “本地数据换机器后还能用吗”

账户文件是纯客户端数据，依赖 Windows DPAPI 时与本机系统和用户上下文有关。不要把 `accounts.json` 理解为用户可携带的云存档；迁移时应提醒用户备份或重新登录。

### “为什么有些模组搜索不到中文名”

中文名库是增强型索引，不是完整数据集。`moddb.rs` 会把 MC百科公开分类目录构造成中英文映射，并配合 Modrinth 精确反查。当数据库下载失败、体积过小或 JSON 格式异常时，只会降级精准匹配，不阻断普通搜索。

### “中文库地址变了怎么办”

当前实现预置了多路候选地址，包含自建服务、分发站镜像、jsDelivr、Release 资产等。若首选源不可用，会逐次尝试下一个，并在全部失败时返回最近错误信息。部署侧不应把 `mcdles.us.ci` 以外的地址当成唯一权威源，应保持 README、分发站、Release 三处一致。

**章节来源**
- [src-tauri/src/auth.rs:200-260](file://src-tauri/src/auth.rs#L200-L260)
- [src-tauri/src/auth.rs:800-880](file://src-tauri/src/auth.rs#L800-L880)
- [src-tauri/src/moddb.rs:160-210](file://src-tauri/src/moddb.rs#L160-L210)

---

## 结论

Minecraft 商店（MCE Store）相关审核并不只看“能不能登录微软”，还要审查三个更关键的安全维度：

1. **身份与域名是否可信。** 设备的登录、授权、XSTS 与 `/minecraft/profile` 都应导向官方或用户可识别的公开地址；Client ID 必须属于申请方，不能被冒用。
2. **二进制与更新是否可溯源。** 安装包、模组资源与中文索引必须有稳定的发布源头与可校验摘要；更新不应静默覆盖程序而不提示。
3. **隐私边界是否清晰。** 令牌、密码和 API Key 的存储位置、加密方式和上传范围必须能在实现中找到对应代码，不能只在 README 中口头承诺。

Aurora Launcher 目前已经具备较完整的合规骨架：自有已过审 Client ID、设备码 OAuth 流程、MSA / LittleSkin / 离线三种登录、DPAPI 本地存储、GitHub Releases 更新、MIT 许可证与较完整的免责声明。下一步的核心任务是：

- 在 README、隐私策略和申请表中保持一致的应用描述；
- 把所有下载链路与更新入口收敛到可审计的唯一权威源；
- 把商店未过审、XSTS 失败和哈希校验失败的提示设计成用户可理解的状态；
- 在任何功能变更后重新走过一次完整登录与更新流程。

只要上述材料与实现保持同步，Aurora Launcher 就能以透明、可核验的方式对接 Minecraft 商店与审核流程。