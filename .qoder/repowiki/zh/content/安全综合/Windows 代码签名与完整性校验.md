# Windows 代码签名与完整性校验

<cite>
**本文引用的文件**
- [scripts/sign-windows.ps1](file://scripts/sign-windows.ps1)
- [scripts/trust-codesign-cert.ps1](file://scripts/trust-codesign-cert.ps1)
- [.github/workflows/build-windows.yml](file://.github/workflows/build-windows.yml)
- [src-tauri/src/update.rs](file://src-tauri/src/update.rs)
- [README.md](file://README.md)
</cite>

## 目录

1. [文档目标与适用范围](#文档目标与适用范围)
2. [Windows 构建、签名与发布流水线](#windows-构建签名与发布流水线)
3. [signtool 时间戳签名与多证书回退机制](#signtool-时间戳签名与多证书回退机制)
4. [将自签名证书导入信任存储](#将自签名证书导入信任存储)
5. [PowerShell 中的证书指纹验证与签名参数](#powershell-中的证书指纹验证与签名参数)
6. [GitHub Actions 中的触发条件与失败语义](#github-actions-中的触发条件与失败语义)
7. [SHA256SUMS 完整性校验链](#sha256sums-完整性校验链)
8. [校验失败诊断与常见故障处理](#校验失败诊断与常见故障处理)
9. [运维建议与最佳实践](#运维建议与最佳实践)

---

## 文档目标与适用范围

Aurora Launcher 在 Windows 平台发布时，同时提供两套可信性保障：

| 保障目标 | 机制 | 关键实现位置 |
| --- | --- | --- |
| 发行版本真实来源 | SHA256 摘要清单及哈希比对 | Release 生成与启动器下载 |
| 可执行文件未被篡改且来自发布者 | signtool 代码签名与证书链验证 | `scripts/sign-windows.ps1`、`scripts/trust-codesign-cert.ps1` |
| CI 自动签名 | GitHub Secrets 驱动的 PFX 密钥解密与调用 | `.github/workflows/build-windows.yml` |
| 运行时的用户提示控制 | 将公钥证书导入 `TrustedPublisher` 或受信任根 | `scripts/trust-codesign-cert.ps1` |

因此，本文面向三类读者：

1. **打包与发布工程师**：需要理解推送 `v*` tag 后 CI 如何构建、签名并生成 `SHA256SUMS.txt`。
2. **本地开发者与企业内部部署者**：需要在不受公共信任的机器上安装、调试并消除 SmartScreen 警告。
3. **安全审核与合规人员**：需要理解离线安装包、在线更新和摘要文件的完整校验边界。

需要特别说明的是：**本项目使用自签名证书，不会获得 Microsoft 公共信任。** README 明确说明发行版带有 `CN=SevenZeroMeowTeam` 的自签名代码签名，首次运行可能出现 SmartScreen 提示，需使用者主动确认。这并不意味着安装包不可信，而是由企业策略或管理员手动导入公钥来消除运行时警告。

**本节来源**
- [README.md:1-105](file://README.md#L1-L105)
- [.github/workflows/build-windows.yml:1-133](file://.github/workflows/build-windows.yml#L1-L133)

---

## Windows 构建、签名与发布流水线

Windows 流水线是一个两步工作流：先构建两个变体，再为标签打正式发布包。

```mermaid
flowchart TD
    Tag["推送 v* 标签"] --> Workflow["触发 Windows Build 工作流"]
    Workflow --> Checkout["检出仓库并准备工具链"]
    Checkout --> Frontend["编译前端资源"]
    Frontend --> RustTest["运行 Rust 单元测试"]
    RustTest --> Installers["构建 standard 与 cn-restricted 两种 NSIS 安装包"]
    Installers --> Collect["收集便携版 exe 与安装器 exe"]
    Collect --> SecretCheck{"是否配置 WINDOWS_CERT_PFX_BASE64"}
    SecretCheck -->|"未配置"| SkipSign["跳过签名并继续上传产物"]
    SecretCheck -->|"已配置"| Decode["写入临时 codesign.pfx"]
    Decode --> FindExe["枚举 staging 下的所有 .exe"]
    FindExe --> Sign["调用 scripts/sign-windows.ps1 逐文件签名"]
    Sign --> Artifacts["上传签名的构建产物"]
    Artifacts --> ReleaseJob{"分支是否为 refs/tags/v"}
    ReleaseJob -->|"是"| VerifyVersion["校验 tag 与 package.json 版本"]
    VerifyVersion --> Assets["重命名资产并计算 SHA256SUMS.txt"]
    Assets --> Publish["创建非草稿 GitHub Release"]
    ReleaseJob -->|"否"| End["仅完成构建任务"]
    SecretCheck -->|"退出 0"| Artifacts
```

**图示来源**
- [.github/workflows/build-windows.yml:1-133](file://.github/workflows/build-windows.yml#L1-L133)
- [scripts/sign-windows.ps1:1-56](file://scripts/sign-windows.ps1#L1-L56)
- [src-tauri/src/update.rs:1-60](file://src-tauri/src/update.rs#L1-L60)

### 矩阵式双变体构建

工作流以 `fail-fast: false` 配合矩阵输出两个变体：

| 变体 | 安装器输出目录 | 主要用途 |
| --- | --- | --- |
| `standard` | `target/release` | 海外及标准环境；便携版与安装版 |
| `cn` | `target/cn/release` | 中国大陆锁区版；便携版与安装版 |

每个变体会注入：

- `AURORA_MS_CLIENT_ID`
- `AURORA_GITHUB_TOKEN`
- `AURORA_BUILD_VERSION`（取自 `github.ref_name`）

`AURORA_BUILD_VERSION` 的作用不在打包本身，而是进入 Tauri 编译期上下文，使启动器能够使用完整的四段版本号做在线版本比较，而不是只在 `CARGO_PKG_VERSION` 大版本变化时才发现更新。

### 发布阶段的 tag 与产物命名

发布作业通过 `if: startsWith(github.ref, 'refs/tags/v')` 限制到标签推送场景。它还要求：

- `tag` 必须等于 `package.json.version`，或者以 `version.` 开头。
- 这样既允许 `v0.7.1` 这样的大版本 tag，也允许 `v0.7.1.9` 这样的第四段小版本 tag。

发布阶段对构建产物进行正式命名，并把带 `setup` 的安装器放入同一份 Release 资产中，供启动器按变体和文件名策略选择。

**本节来源**
- [.github/workflows/build-windows.yml:20-133](file://.github/workflows/build-windows.yml#L20-L133)
- [README.md:60-90](file://README.md#L60-L90)

---

## signtool 时间戳签名与多证书回退机制

`scripts/sign-windows.ps1` 是 Windows 构建产物的签名入口。它对外暴露以下参数：

| 参数 | 必填 | 默认值 | 作用 |
| --- | --- | --- | --- |
| `$Path` | 是 | 无 | 待签名文件或 exe 路径数组 |
| `$Pfx` | 与 `-Thumbprint` 二选一 | 无 | PFX 密码文件路径 |
| `$PfxPassword` | 与 `-Pfx` 搭配 | 无 | PFX 导出密码 |
| `$Thumbprint` | 与 `-Pfx` 二选一 | 无 | 已安装在机器上的证书指纹 |
| `$TimestampUrl` | 否 | `http://timestamp.digicert.com` | RFC 3161 时间戳服务器地址 |

### 核心执行流程

```mermaid
flowchart TD
    Start["PowerShell 脚本开始"] --> Mode["确定签名模式"]
    Mode --> FindTool{"能否找到 signtool.exe"}
    FindTool -->|"否"| FailSdk["抛出 Windows SDK 缺失错误"]
    FindTool -->|"是"| RequireCert{"Pfx 还是 Thumbprint"}
    RequireCert -->|"两者都缺"| FailMode["抛出需要提供 -Pfx 或 -Thumbprint"]
    RequireCert -->|"有效"| Iterate["遍历 Path 中的每个文件"]
    Iterate --> Exists{"文件是否存在"}
    Exists -->|"不存在"| FailFile["抛出文件不存在错误"]
    Exists -->|"存在"| BuildArgs["拼装 /fd sha256 签名参数"]
    BuildArgs --> HasPfx{"是否传入 Pfx"}
    HasPfx -->|"是"| UsePfx["加入 /f 与 /p"]
    HasPfx -->|"否"| UseThumb["加入 /sha1 指纹"]
    UsePfx --> AddTz{"是否设置 TimestampUrl"}
    UseThumb --> AddTz
    AddTz -->|"是"| SignCmd["调用 signtool sign"]
    AddTz -->|"否"| SignCmd
    SignCmd --> ExitCode{"退出码是否为零"}
    ExitCode -->|"非零"| ThrowFail["抛出不包含具体退出码的失败信息"]
    ExitCode -->|"零"| Verify["用 verify /pa 检查公开信任链"]
    Verify --> Verified{"verify 是否成功"}
    Verified -->|"否"| Warning["记录自签名预期警告"]
    Verified -->|"是"| Success["输出签名验证通过"]
    Warning --> Next["处理下一个文件"]
    Success --> Next
    Next --> Done["全部完成后显式 exit 0"]
    FailSdk --> End([退出])
    FailMode --> End
    FailFile --> End
    ThrowFail --> End
    Done --> End
```

**图示来源**
- [scripts/sign-windows.ps1:1-56](file://scripts/sign-windows.ps1#L1-L56)

### 签名算法始终为 SHA256

签名时固定使用 `/fd sha256`，这是当前 Windows 代码签名推荐的最小强度。即使调用方没有提供 PFX，也不会回退为较旧的 SHA1 摘要算法——只有“用于定位证书的标识”会改用指纹，而摘要仍是 SHA256。

### 多证书回退通过 $Pfx 与 $Thumbprint 实现

脚本本身不维护证书池，但它的两段入参天然支持多证书切换：

1. **优先使用 `$Pfx`**：适用于 CI 中把二进制 PFX 写入临时目录并以明文密码传参的场景。
2. **回退到 `$Thumbprint`**：适用于本地开发机或已导入证书环境的场景，无需传递密钥字节。
3. **二者都不提供时**，脚本立即失败，避免静默产生无密钥签名。

这是一种“调用方选择的证书来源回退”，不是“在同一个文件上尝试多个证书”。如果企业有多个签署证书，应分别预置于不同机器或环境变量，并通过 CI 配置决定最终选择哪一个。

### 时间戳的作用是保护既有签名

添加 `/tr` 与 `/td sha256` 后，Windows 会在签名中加入可验证的时间戳。其价值是：

| 场景 | 不带时间戳的结果 | 带时间戳的结果 |
| --- | --- | --- |
| 证书在发行时有效、后续过期 | 某些旧验证路径可能对过期签名更敏感 | 仍能证明“该文件已在证书有效期内被签名” |
| 证书到期后仍需查看历史发行版本 | 可用性下降 | 历史签名仍然具备更强的可信证明力 |
| CI 机器网络不可达 | 签名直接失败 | 同样失败，因此时间戳服务器可用性会直接影响签名步骤 |

`$ErrorActionPreference = "Stop"` 让 PowerShell 在执行原生命令失败时保持可捕获的失败语义。

### 签名失败会中断整个 job

当 `signtool` 返回非零退出码时，脚本使用 `throw` 抛出“签名失败：文件路径”。由于 GitHub Actions 默认把非零进程退出码视为 job 失败，这一步会中断该矩阵条目。需要注意的是：

- `throw` 只说明哪个文件失败，不包含 `signtool` 的原始退出号。
- 若问题在于时间戳服务器，实际原因是网络超时或 TLS 握手失败，而非文件内容损坏。
- 修复后可重新推送标签或触发 workflow dispatch，但已经生成的 Release 资产不会自动替换。

**本节来源**
- [scripts/sign-windows.ps1:1-56](file://scripts/sign-windows.ps1#L1-L56)

---

## 将自签名证书导入信任存储

`scripts/trust-codesign-cert.ps1` 解决的是“已签名但用户看到警告”的问题，而不是改变文件本身的哈希或签名。它把公钥证书导入 LocalMachine 作用域的证书存储。

```mermaid
flowchart TD
    Start["以管理员身份运行脚本"] --> Admin{"是否管理员权限"}
    Admin -->|"否"| RequireAdmin["抛出管理员权限错误"]
    Admin -->|"是"| SearchCert["从当前用户与本地计算机的 My 商店查找证书"]
    SearchCert --> Found{"是否找到匹配指纹"}
    Found -->|"是"| CheckMatch{"指纹是否与输入一致"}
    Found -->|"否"| CerCheck{"是否传入有效的 -CerPath"}
    CerCheck -->|"是"| LoadCer["从外部 .cer 加载 X509Certificate2"]
    CerCheck -->|"否"| MissingCert["抛出找不到证书的错误"]
    CheckMatch -->|"不匹配"| ThumbMismatch["抛出证书指纹不匹配错误"]
    CheckMatch -->|"匹配"| TargetStores["准备 Root 与 TrustedPublisher 目标存储"]
    LoadCer --> TargetStores
    TargetStores --> Already{"该商店是否已有此指纹"}
    Already -->|"是"| AlreadyOk["输出已存在"]
    Already -->|"否"| CheckOnly{"是否启用 -CheckOnly"}
    CheckOnly -->|"是"| ExpectMissing["输出缺失但不写入"]
    CheckOnly -->|"否"| WriteStore["打开 LocalMachine 商店并添加证书"]
    WriteStore --> DoneOk["输出已导入结果"]
    AlreadyOk --> DoneOk
    ExpectMissing --> DoneOk
```

**图示来源**
- [scripts/trust-codesign-cert.ps1:1-49](file://scripts/trust-codesign-cert.ps1#L1-L49)

### 证书查找顺序

脚本的证书定位优先级如下：

1. 当前用户证书商店 `Cert:\CurrentUser\My`。
2. 本地计算机证书商店 `Cert:\LocalMachine\My`。
3. 如果都没有，则使用 `-CerPath` 指定的公钥证书文件。

注意：这个脚本只是导入**公钥证书**。要恢复一个无法验证的私钥环境，还需要另行使用 PFX 私钥重新申请或导出证书；仅持有 `.cer` 无法完成代码签名，只能帮助消除用户侧信任警告。

### 双目标存储：Root 与 TrustedPublisher

脚本依次处理：

| 存储 | 适用场景 |
| --- | --- |
| `LocalMachine\Root` | 让 `verify /pa` 等严格路径认为证书链受信任 |
| `LocalMachine\TrustedPublisher` | 减少安装器和部分组件的未知发布者提示 |

`TrustedPublisher` 更适合企业内网终端集中下发；`Root` 影响范围更大，可能放宽整体系统证书校验面，因此不建议在非受控设备上随意添加。

### `-CheckOnly` 可用于审计

当脚本处于仅检查模式时：

- 已存在的商店条目只输出提示信息。
- 缺失的条目输出 `缺失：LocalMachine\storeName`。
- 任何修改都不会写入磁盘。

这在 CI 中非常有用：可以在构建前用 `scripts/trust-codesign-cert.ps1 -Thumbprint xxx -CerPath cert.cer -CheckOnly` 预检环境是否符合预期。

**本节来源**
- [scripts/trust-codesign-cert.ps1:1-49](file://scripts/trust-codesign-cert.ps1#L1-L49)

---

## PowerShell 中的证书指纹验证与签名参数

### 指纹验证的三个层次

| 层次 | 发生位置 | 验证内容 | 失败后果 |
| --- | --- | --- | --- |
| 脚本参数层 | `sign-windows.ps1` | 证书来源只能是 PFX 或 Thumbprint | 脚本提前失败 |
| 证书匹配层 | `trust-codesign-cert.ps1` | 现有证书或加载证书的指纹必须等于 `-Thumbprint` | 抛出“证书指纹不匹配” |
| Windows 验证层 | `signtool verify` | 证书链、时间戳、签名状态 | 自签名在未导入根证书时返回非零，脚本转为警告 |

这意味着指纹不一致是一种**前置校验错误**，而不是普通日志。因此，在企业环境中，证书更新后应该同步更新：

1. `-Thumbprint` 参数；
2. `PFX_BASE64` 对应的私有证书；
3. 分发端导入的公钥证书指纹；
4. 启动器更新逻辑中仍应依赖 SHA256 摘要，因为指纹不是下载通道的一部分。

### 与 `update.rs` 中的数字指纹校验关系

Rust 侧不直接使用 PowerShell 指纹，但它承担同一目的：确保下载的文件与发布端声明一致。它使用 64 位十六进制字符串作为 SHA256 摘要，并对每一行做最小合法性检查。因此，“指纹”在 PowerShell 中是证书标识，而在更新链路中则是文件摘要标识，不应混淆。

**本节来源**
- [scripts/sign-windows.ps1:20-50](file://scripts/sign-windows.ps1#L20-L50)
- [scripts/trust-codesign-cert.ps1:20-35](file://scripts/trust-codesign-cert.ps1#L20-L35)
- [src-tauri/src/update.rs:80-105](file://src-tauri/src/update.rs#L80-L105)

---

## GitHub Actions 中的触发条件与失败语义

### 何时触发

| 事件 | 是否触发 |
| --- | --- |
| 手工运行 `workflow_dispatch` | 是 |
| 推送 `v*` 标签 | 是 |
| 普通 branch push | 否 |
| PR 合并 | 否 |

Release 作业额外通过 `needs: build` 和 `starts_with(github.ref, 'refs/tags/v')` 限制。这意味着：

- 构建作业在任何推送 `v*` tag 时都会运行。
- 发布作业只会真正创建 Release。
- 如果签名失败，构建作业失败，Release 作业不会被执行。

### 签名失败属于硬失败

签名步骤没有使用 `continue-on-error`。因此：

1. `signtool` 报非零退出码 → `throw`。
2. PowerShell 脚本退出码非零。
3. Actions 标记该 job 失败。
4. `upload-artifact` 不会覆盖失败的构建状态。
5. Release job 因依赖失败而不运行。

这是一个故意保守的设计：未经过完整签名的产物不应被视为正式 Release 资产。

### 未配置证书的语义是“跳过并成功”

如果未设置 `WINDOWS_CERT_PFX_BASE64`，脚本仅输出提示信息并 `exit 0`。这是为了兼容公开仓库或没有私钥的 CI 分支。因此，**构建成功不等于产物已签名**，需要观察日志确认是否真的执行了签名步骤。

### 重试建议

| 失败原因 | 建议处理方式 |
| --- | --- |
| 临时网络超时 | 等待几分钟重试 workflow dispatch，或使用 `Retry` 类 Action 包裹签名 step |
| 时间戳服务器不可达 | 检查 CI 出站代理规则、TLS 白名单，或使用可控的企业时间戳服务 |
| 证书过期 | 更换证书并重新上传 `PFX_BASE64` |
| 签名过程中工件被后续步骤修改 | 不要在签名之后、Release 之前再次复制、压缩或改写 exe |
| 单变体失败 | `fail-fast: false` 会让另一个变体继续，便于缩小故障范围 |

**本节来源**
- [.github/workflows/build-windows.yml:1-55](file://.github/workflows/build-windows.yml#L1-L55)
- [.github/workflows/build-windows.yml:88-110](file://.github/workflows/build-windows.yml#L88-L110)
- [.github/workflows/build-windows.yml:112-133](file://.github/workflows/build-windows.yml#L112-L133)

---

## SHA256SUMS 完整性校验链

完整校验链可以拆成四个阶段：生成、发布、下载、比对。

```mermaid
flowchart LR
    Build["CI 构建安装包"] --> Sign["Windows 代码签名"]
    Sign --> Generate["generate-context 与产物就绪"]
    Generate --> Hash["release 阶段计算每个 .exe 的 SHA256"]
    Hash --> Sum["写入 release/SHA256SUMS.txt"]
    Sum --> Upload["随 Release 资产一起上传"]
    Upload --> UserDownload["用户或启动器下载 Release 与 SHA256SUMS.txt"]
    UserDownload --> FetchSum["获取 SHA256SUMS.txt"]
    FetchSum --> Lookup["按资产名查摘要表"]
    Lookup --> DownloadAsset["下载对应 exe"]
    DownloadAsset --> StreamHash["边下载边计算 SHA256"]
    StreamHash --> Compare{"期望摘要与实际摘要一致"}
    Compare -->|"是"| Rename["写入最终 exe 并通知界面"]
    Compare -->|"否"| CleanAndFail["清理 part 与目标文件<br/>提示校验失败"]
```

**图示来源**
- [.github/workflows/build-windows.yml:112-133](file://.github/workflows/build-windows.yml#L112-L133)
- [src-tauri/src/update.rs:180-270](file://src-tauri/src/update.rs#L180-L270)
- [src-tauri/src/update.rs:270-520](file://src-tauri/src/update.rs#L270-L520)

### 发布端生成 SHA256SUMS.txt

CI 的发布 step 会为 `release` 目录中的所有 exe 逐个执行文件哈希计算，并使用小写十六进制输出，格式遵循 `sha256sum` 标准习惯：

- 前段为 64 位 SHA256 摘要。
- 中间是两个空格。
- 后段为 Windows 形式资产名。
- 文件以 LF 换行结束，避免 Linux/macOS 用户使用 `sha256sum -c` 报“No such file or directory”。

这一点很重要：如果摘要文件被编辑器改成了 CRLF 或混合换行，第三方校验工具的行为会出现差异。当前实现通过 PowerShell 写入 LF 换行文本，尽量保持跨平台工具一致性。

### 启动器侧解析摘要列表

`tcheck_for_update` 在下载资产前先获取 `SHA256SUMS.txt`，并从该文本中提取每个资产的预期摘要。解析时做了三项过滤：

1. 只取每行前两个部分，以第一个空格为界。
2. 摘要不是 64 个字符。
3. 摘要不是 ASCII 十六进制字符。

不合法的行会被忽略，而不是让整个更新流程崩溃。这提高了容错性，但也意味着摘要文件中某一行损坏不会自动阻止用户下载其他合法版本资产。

### 启动器侧边下载边哈希

`download_update` 和底层 `download_update_file_with` 构成更新下载核心：

1. 校验下载地址必须是官方 Release 域名或 GitHub objects 域名。
2. 仅保留安全字符作为本地文件名。
3. 使用 `.part` 临时文件持久化进度。
4. 流式计算 SHA256。
5. 完成后再移动到最终路径。
6. 把期望摘要与实时摘要逐项比对。

若摘要不一致：

- 删除 `.part` 临时文件。
- 删除目标 exe。
- 返回“更新文件 SHA256 校验失败（期望 …，实际 …）”。

这种设计避免了出现“下载完但未校验成功”的中态残留文件。

### 更新下载的健壮性特征

| 场景 | 行为 |
| --- | --- |
| 断网或连接重置 | 最多重试 5 次，间隔从 600ms 递增 |
| HTTP 416 Range 越界 | 丢弃临时文件从头下载 |
| 服务器不支持 Range，返回 200 全量 | 丢弃已收数据重新下载 |
| 文件大小超过 512 MiB | 主动中止并报错 |
| part 已完整但校验未完成 | 直接读取已有文件完成哈希，避免重复下载 |
| 最终移动失败 | 报告更新文件写入失败 |

更新总超时为 600 秒，适用于数 MB 级安装包的慢速链路，同时用 `UPDATE_MAX_BYTES` 防止恶意超大响应持续占用内存。

### 便携版与安装版的选择

校验成功后，启动器还有一次路径校验：

- 更新文件必须位于更新目录。
- 必须是 exe。
- 文件名中必须包含 `setup`。

如果不包含 `setup`，提示“便携版不支持自动更新，请退出启动器后手动替换文件”。因此便携版用户虽然能完成哈希比对，也不能走自动安装器的就地覆盖流程。

**本节来源**
- [src-tauri/src/update.rs:200-260](file://src-tauri/src/update.rs#L200-L260)
- [src-tauri/src/update.rs:260-520](file://src-tauri/src/update.rs#L260-L520)
- [src-tauri/src/update.rs:520-600](file://src-tauri/src/update.rs#L520-L600)
- [.github/workflows/build-windows.yml:112-133](file://.github/workflows/build-windows.yml#L112-L133)

---

## 校验失败诊断与常见故障处理

### 证书相关失败

#### 症状一：找不到 signtool.exe

**原因**：Windows SDK 未安装，或 `Program Files (x86)\Windows Kits\10\bin` 下不存在 x64 signtool。

**诊断命令**

| 命令 | 目的 |
| --- | --- |
| `Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin" -Recurse -Filter "signtool.exe"` | 列举可用的 signtool |
| `Get-Command signtool` | 检查 PATH 是否可直接调用 |
| `Get-CimInstance Win32_Product | Where{$_.Name -like "*SDK*"}` | 快速判断是否安装 Windows SDK |

**修复步骤**

1. 安装最新 Windows SDK。
2. 重新打开 PowerShell，使环境变量生效。
3. 若在 CI runner 上出现，需升级 runner image 或显式安装 SDK。

#### 症状二：需要 -Pfx 或 -Thumbprint

**原因**：脚本不能在没有证书来源的情况下签名。

**修复**：

- CI：使用 `WINDOWS_CERT_PFX_BASE64` 与 `WINDOWS_CERT_PASSWORD`。
- 本地：使用 `-Thumbprint` 指向本机的受信任签名证书，或通过 `-Pfx` 指定临时 PFX。

#### 症状三：需要管理员权限

**原因**：导入或读取 LocalMachine 证书商店需要提升权限。

**诊断命令**

```powershell
[Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent() | Format-List IsInRole
```

**修复**：

1. 右键 PowerShell，选择“以管理员身份运行”。
2. 重新执行 `scripts/trust-codesign-cert.ps1`。

#### 症状四：证书指纹不匹配

**原因**：证书已更换或加载的是旧证书。

**诊断命令**

```powershell
Get-ChildItem Cert:\LocalMachine\My, Cert:\CurrentUser\My | Select-Object Subject, Thumbprint, NotAfter
```

**修复**

1. 确认当前系统中实际指纹。
2. 同步更新签发脚本参数、CI 中的证书指纹。
3. 重新导入对应 `.cer` 到目标存储。

#### 症状五：时间戳服务器不可达

**原因**：出站网络被代理、防火墙或 DNS 拦截，无法访问 DigiCert 时间戳服务。

**诊断命令**

```powershell
curl.exe -sI http://timestamp.digicert.com
```

**修复**

1. 在 CI 出站代理配置中添加时间戳域名。
2. 将 `$TimestampUrl` 替换为企业内部可信时间戳服务。
3. 注意：去掉时间戳会使历史发行版的验证能力下降，通常不建议永久关闭。

#### 症状六：证书已过期

**原因**：颁发机构颁发的证书有效期已过。

**诊断命令**

```powershell
Get-AuthenticodeSignature "staging\*.exe" | Select-Object File, Status, SignerCertificate
```

**修复**

1. 向 CA 申请新证书。
2. 更新 `WINDOWS_CERT_PFX_BASE64`。
3. 更新 CI 中的 `-Thumbprint`。
4. 重新构建并发布新版本；不要试图用新证书签名旧二进制以复用 tag。

### 哈希完整性相关失败

#### 症状七：更新文件 SHA256 校验失败

**原因**：

- 网络传输损坏。
- `SHA256SUMS.txt` 与下载到的 exe 不对应。
- 发布阶段计算摘要与上传文件不一致。
- CI 在签名后意外修改了文件。

**诊断命令**

```powershell
Get-FileHash "下载路径\Aurora-Launcher-*.exe" -Algorithm SHA256
Get-Content "$PWD\release\SHA256SUMS.txt" | Where{$_.Trim().Split(" ")[1] -eq "Aurora-Launcher-*.exe"}
```

**修复**

1. 删除客户端更新目录中的 `.part` 和旧 exe。
2. 重新下载 Release。
3. 如果使用命令行，用 `sha256sum -c SHA256SUMS.txt` 校验摘要文件自身与所有资产。
4. 若始终不一致，检查发布 job 是否在计算哈希后又对产物做了二次写入。

#### 症状八：sha256sum -c 报 No such file or directory

**原因**：摘要文件行尾使用了 CRLF，而 Unix 工具把 `\r` 识别进文件名。

**修复**：当前 CI 已使用 LF 换行写入。如果自行生成摘要文件，应使用 `WriteAllText + "`n"`，或用专用工具输出 `sha256sum` 兼容格式，不要用 Windows 记事本保存。

#### 症状九：便携版无法自动更新

**原因**：文件名不含 `setup`，或运行环境选择便携版。

**提示**：这是预期安全设计。便携版用户应退出启动器后手动替换文件，并用 `SHA256SUMS.txt` 校验新文件。

### 常见问题对照表

| 现象 | 最可能的根因 | 首选排查点 |
| --- | --- | --- |
| Job 报“找不到 signtool.exe” | 未安装 Windows SDK | Windows Kits 路径 |
| Job 报“需要 -Pfx 或 -Thumbprint” | 未传入证书来源 | secrets 与 step 变量 |
| 构建成功但没有签名 | 缺少 `WINDOWS_CERT_PFX_BASE64` | Workflow 日志 |
| “证书指纹不匹配” | 证书变更后未更新指纹 | 证书商店实际指纹 |
| “更新文件 SHA256 校验失败” | 下载内容与摘要不符 | 网络连接、Release 资源、缓存 |
| 安装器报非法更新文件 | 便携版或不带 setup 的 exe | 变体与文件名策略 |
| 签名成功但仍提示未知发布者 | 公钥未导入 `TrustedPublisher` 或 Root | `trust-codesign-cert.ps1` |

**本节来源**
- [scripts/sign-windows.ps1:1-56](file://scripts/sign-windows.ps1#L1-L56)
- [scripts/trust-codesign-cert.ps1:1-49](file://scripts/trust-codesign-cert.ps1#L1-L49)
- [src-tauri/src/update.rs:200-260](file://src-tauri/src/update.rs#L200-L260)
- [src-tauri/src/update.rs:520-600](file://src-tauri/src/update.rs#L520-L600)

---

## 运维建议与最佳实践

### 企业内网部署建议

1. **在交付镜像中包含证书**：通过 `trust-codesign-cert.ps1` 把 `CN=SevenZeroMeowTeam` 的公钥导入 `LocalMachine\TrustedPublisher`，减少首次启动弹窗。
2. **仅在必要机器开启 Root 导入**：除非组织明确接受 Root 级信任变更，否则优先导入 TrustedPublisher。
3. **用 `-CheckOnly` 做上线前自检**：避免因权限不足或指纹失效导致部署中途失败。
4. **用独立变量管理证书指纹**：不要让签名证书和摘要校验共用同一“指纹”概念。
5. **将时间戳服务器纳入站点出站策略**：证书过期后仍有时间戳的版本应仍可被证明来源。

### CI 安全性注意事项

| 风险 | 建议 |
| --- | --- |
| PFX 以 Base64 存在 secrets 中 | 这是合理做法；确保 secrets 仅限组织内部可见 |
| 明文密码进入日志 | 避免使用 `$env:PFX_PASSWORD` 打印，当前脚本也没有这样做 |
| 失败签名产物进入 Release | 已通过 `needs: build` 阻断 |
| 人工伪造 Release 资产 | 应由用户通过 `SHA256SUMS.txt` 校验；不要只看文件名 |
| CI 跳过签名后仍显示“构建成功” | 发布前用 `Get-AuthenticodeSignature` 复核 |

### 签名后禁止二次修改

任何在 `scripts/sign-windows.ps1` 之后对 `.exe` 进行增删字节的操作，都会破坏两个层面的完整性：

1. Windows 代码签名不再与文件内容一致；
2. `SHA256SUMS.txt` 中的哈希也不再匹配。

因此，CI 的正确顺序应是：构建 → 收集 → 签名 → 计算哈希 → 生成摘要 → 发布。不要对已签名文件再执行 zip、复制改写、体积优化或嵌入额外资源。

### 版本与摘要的一致性边界

`AURORA_BUILD_VERSION`、Release tag、`package.json.version` 与 `SHA256SUMS.txt` 必须保持联动关系：

- 大版本 tag 应等于 `package.json.version`。
- 四段小版本 tag 只要求前三段相等。
- 每次发布都必须重新计算 `SHA256SUMS.txt`。
- 启动器对比版本号时用 `AURORA_BUILD_VERSION`，下载时再用 `SHA256SUMS.txt` 校验内容。

这两条链条相互补充：版本比较负责决定是否更新，SHA256 负责保证下载内容不被篡改。

**本节来源**
- [.github/workflows/build-windows.yml:60-133](file://.github/workflows/build-windows.yml#L60-L133)
- [scripts/trust-codesign-cert.ps1:25-49](file://scripts/trust-codesign-cert.ps1#L25-L49)
- [scripts/sign-windows.ps1:25-56](file://scripts/sign-windows.ps1#L25-L56)
- [README.md:60-100](file://README.md#L60-L100)