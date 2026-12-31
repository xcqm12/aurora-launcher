import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  ArrowUpCircle,
  Boxes,
  Brush,
  Check,
  ChevronRight,
  Clock,
  Database,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  Feather,
  FileText,
  Flame,
  FolderOpen,
  Gamepad2,
  Globe2,
  Heart,
  History,
  Image as ImageIcon,
  Layers3,
  LoaderCircle,
  Map as MapIcon,
  Monitor,
  Music2,
  PackageOpen,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  ScrollText,
  Search,
  Server as ServerIcon,
  Settings2,
  Share2,
  ShieldCheck,
  Sparkles,
  Sun,
  Moon,
  Trash2,
  Wrench,
  X,
} from "lucide-react";
import {
  api,
  isAndroid,
  AccountView,
  AppInfo,
  DeviceCode,
  AppSettings,
  Changelog,
  MusicTrack,
  LyricsResult,
  PlaylistTrack,
  RemotePlaylist,
  SavedPlaylist,
  ChangelogEntry,
  ConfigEntry,
  CompatOutcome,
  CompatReport,
  CompatMod,
  ConfigAdjust,
  DeviceProbe,
  AndroidRuntimeStatus,
  AndroidBootReport,
  ContentItem,
  ContentKind,
  ContentSummary,
  CurseForgeFile,
  UpdateAsset,
  UpdateCheck,
  UpdateProgress,
  DiscoverItem,
  Instance,
  LoaderCatalog,
  ModBackupInfo,
  ModMeta,
  ModUpdateEntry,
  ModUpdateReport,
  DependencyInfo,
  ResourceFile,
  ResourceVersion,
  ServerEntry,
  ServerInput,
  VersionManifest,
  YggdrasilProfile,
  LittleSkinOauthDevice,
  ResourceProgressPayload,
  MpStatus,
  LoaderProgressPayload,
  AiSettingsView,
  WorldRollbackEvent,
  RuntimeOverview,
  RuntimeProgressEvent,
  WorldSnapshot,
} from "./api";

type View = "home" | "browse" | "instances" | "loaders" | "settings" | "changelog" | "music";
type ResourceKind = "mod" | "modpack" | "datapack" | "resourcepack" | "shader" | "world";
type LoaderId =
  | "vanilla"
  | "optifine"
  | "forge"
  | "neoforge"
  | "fabric"
  | "legacyfabric"
  | "cleanroom"
  | "labymod"
  | "liteloader";
type Icon = typeof Boxes;

const resourceKinds: { id: ResourceKind; label: string; icon: Icon }[] = [
  { id: "mod", label: "模组", icon: Boxes },
  { id: "modpack", label: "整合包", icon: PackageOpen },
  { id: "datapack", label: "数据包", icon: Database },
  { id: "resourcepack", label: "资源包", icon: Layers3 },
  { id: "shader", label: "光影包", icon: Sparkles },
  { id: "world", label: "世界", icon: Globe2 },
];

const loaderEntries: { id: LoaderId; label: string; icon: Icon; short: string }[] = [
  { id: "vanilla", label: "Minecraft", icon: Gamepad2, short: "原版" },
  { id: "optifine", label: "OptiFine", icon: Sparkles, short: "优化" },
  { id: "forge", label: "Forge", icon: Wrench, short: "模组" },
  { id: "neoforge", label: "NeoForge", icon: Flame, short: "模组" },
  { id: "fabric", label: "Fabric", icon: Layers3, short: "模组" },
  { id: "legacyfabric", label: "Legacy Fabric", icon: History, short: "旧版" },
  { id: "cleanroom", label: "Cleanroom", icon: Brush, short: "1.12.2" },
  { id: "labymod", label: "LabyMod", icon: Monitor, short: "客户端" },
  { id: "liteloader", label: "LiteLoader", icon: Feather, short: "旧版" },
];

const loaderOptions = [
  { id: "", label: "任意加载器" },
  { id: "fabric", label: "Fabric" },
  { id: "forge", label: "Forge" },
  { id: "neoforge", label: "NeoForge" },
  { id: "quilt", label: "Quilt" },
  { id: "legacyfabric", label: "Legacy Fabric" },
  { id: "liteloader", label: "LiteLoader" },
  { id: "iris", label: "Iris" },
  { id: "optifine", label: "OptiFine" },
];

const sortOptions = [
  { id: "downloads", label: "热门下载" },
  { id: "relevance", label: "相关度" },
  { id: "updated", label: "最近更新" },
  { id: "newest", label: "最新发布" },
];

const kindLabels: Record<ResourceKind, string> = {
  mod: "模组",
  modpack: "整合包",
  datapack: "数据包",
  resourcepack: "资源包",
  shader: "光影包",
  world: "世界",
};

function loaderLabel(id: string) {
  return loaderEntries.find((item) => item.id === id)?.label ?? id;
}

// 加载器版本比较：按数字段逐个比较（0.16.0 > 0.15.4、47.4.0 > 47.3.12），
// 段数不同时短的补 0；OptiFine 这类带日期/字母的版本名取其中数字近似排序。
function compareLoaderVersions(a: string, b: string) {
  const rank = (value: string) => (value.match(/\d+/g) ?? []).map(Number);
  const left = rank(a);
  const right = rank(b);
  for (let i = 0; i < Math.max(left.length, right.length); i += 1) {
    const diff = (left[i] ?? 0) - (right[i] ?? 0);
    if (diff !== 0) return diff;
  }
  return 0;
}

function modrinthLoaderFor(loader: string): string | undefined {
  switch (loader) {
    case "fabric":
    case "legacyfabric":
      return "fabric";
    case "forge":
      return "forge";
    case "neoforge":
      return "neoforge";
    case "quilt":
      return "quilt";
    case "liteloader":
      return "liteloader";
    default:
      return undefined;
  }
}

function cfLoaderFor(loader: string): number | undefined {
  switch (loader) {
    case "forge":
      return 1;
    case "liteloader":
      return 3;
    case "fabric":
    case "legacyfabric":
      return 4;
    case "quilt":
      return 5;
    case "neoforge":
      return 6;
    default:
      return undefined;
  }
}

function formatNumber(value: number): string {
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(1)}M`;
  if (value >= 1_000) return `${(value / 1_000).toFixed(1)}K`;
  return String(value);
}

function formatDate(value: string): string {
  if (!value) return "未知";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value.slice(0, 10);
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
}

function formatBytes(bytes: number): string {
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GiB`;
  if (bytes >= 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MiB`;
  return `${Math.max(1, Math.round(bytes / 1024))} KiB`;
}

function App() {
  const [view, setView] = useState<View>("home");
  const [kind, setKind] = useState<ResourceKind>("mod");
  const [loaderFocus, setLoaderFocus] = useState<LoaderId>("fabric");
  const [instances, setInstances] = useState<Instance[]>([]);
  const [activeId, setActiveId] = useState("");
  const [manifest, setManifest] = useState<VersionManifest | null>(null);
  const [settings, setSettings] = useState<AppSettings>({
    proxy: "",
    sakura_enabled: false,
    shared_game_dir: "",
    download_source: "official",
    ms_client_id: "",
    active_account: "",
  });
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [sakura, setSakura] = useState("");
  const [javaCount, setJavaCount] = useState(0);
  const [notice, setNotice] = useState("");
  const [showCreate, setShowCreate] = useState(false);

  const activeInstance = instances.find((item) => item.id === activeId);

  const refreshInstances = async () => {
    const list = await api.instances();
    setInstances(list);
    setActiveId((current) =>
      list.some((item) => item.id === current) ? current : (list[0]?.id ?? ""),
    );
  };

  const refreshInfo = async () => {
    try {
      setInfo(await api.info());
    } catch (error) {
      setNotice(String(error));
    }
  };

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const [appInfo, list, manifestData, appSettings, javaList] = await Promise.all([
          api.info(),
          api.instances(),
          api.versions().catch(() => null),
          api.settings(),
          api.java().catch(() => []),
        ]);
        if (cancelled) return;
        setInfo(appInfo);
        setInstances(list);
        setActiveId(list[0]?.id ?? "");
        setManifest(manifestData);
        setSettings(appSettings);
        setJavaCount(javaList.length);
        if (appSettings.sakura_enabled) {
          api
            .sakura()
            .then((background) => {
              if (!cancelled) setSakura(background.data_url);
            })
            .catch(() => undefined);
        }
      } catch (error) {
        if (!cancelled) setNotice(String(error));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    const unlisten = listen<{ instance_id: string; message: string }>("mod-auto-rollback", (event) => {
      publishModUpdateReport(event.payload.instance_id, null);
      setNotice(`检测到游戏启动崩溃，已自动回退模组并重新启动：${event.payload.message}`);
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    const unlisten = listen<WorldRollbackEvent>("world-rollback", (event) => {
      setNotice(`存档保护：${event.payload.message}`);
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, []);

  const saveSettings = async (next: AppSettings) => {
    try {
      await api.saveSettings(next);
      setSettings(next);
      if (next.sakura_enabled) {
        const background = await api.sakura();
        setSakura(background.data_url);
      } else {
        setSakura("");
      }
    } catch (error) {
      setNotice(String(error));
    }
  };

  const refreshSakura = async () => {
    try {
      const background = await api.sakura(true);
      setSakura(background.data_url);
    } catch (error) {
      setNotice(String(error));
    }
  };

  /* 界面主题：把解析后的值写到 <html data-theme>，CSS 据此切换 token。 */
  const resolveTheme = (mode: string) =>
    mode === "system"
      ? window.matchMedia("(prefers-color-scheme: light)").matches
        ? "light"
        : "dark"
      : mode === "light"
        ? "light"
        : "dark";

  useEffect(() => {
    const apply = () => {
      const resolved = resolveTheme(settings.ui_theme || "dark");
      document.documentElement.dataset.theme = resolved;
      document
        .querySelector('meta[name="theme-color"]')
        ?.setAttribute("content", resolved === "light" ? "#eef2f8" : "#080b14");
    };
    apply();
    if ((settings.ui_theme || "dark") !== "system") return;
    const mq = window.matchMedia("(prefers-color-scheme: light)");
    mq.addEventListener("change", apply);
    return () => mq.removeEventListener("change", apply);
  }, [settings.ui_theme]);

  const toggleTheme = () => {
    const next = resolveTheme(settings.ui_theme || "dark") === "light" ? "dark" : "light";
    void saveSettings({ ...settings, ui_theme: next });
  };

  const openExternal = (url: string) => {
    void api.openExternal(url).catch((error) => setNotice(String(error)));
  };

  const titles: Record<View, string> = {
    home: "总览",
    browse: `${kindLabels[kind]}下载`,
    instances: "游戏实例",
    loaders: `${loaderLabel(loaderFocus)} 安装`,
    settings: "设置",
    changelog: "更新内容",
    music: "音乐舱",
  };

  return (
    <div className={`app-shell ${sakura ? "with-sakura" : ""}`}>
      {sakura && (
        <>
          <div
            className="sakura-layer"
            style={{ backgroundImage: `url(${sakura})` }}
            aria-hidden="true"
          />
          <div className="sakura-shade" aria-hidden="true" />
        </>
      )}
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-mark">✦</div>
          <div className="brand-copy">
            <strong>AURORA</strong>
            <small>MINECRAFT LAUNCHER</small>
          </div>
        </div>

        {/* 手机侧栏只留七个顶级入口（参考 FCL 的 left_menu）：桌面那份 6 个资源类目 + 9 个加载器
            在 360 CSS px 的横屏里要滚两屏才能摸到「设置」。这些细分类目改由页面内的 chip 行承接，
            桌面端反过来隐藏这一组，避免出现两套导航。 */}
        <SideSection className="nav-mobile">
          <SideButton
            active={view === "home"}
            icon={Sparkles}
            label="总览"
            onClick={() => setView("home")}
          />
          <SideButton
            active={view === "browse"}
            icon={FolderOpen}
            label="资源"
            onClick={() => setView("browse")}
          />
          <SideButton
            active={view === "loaders"}
            icon={Download}
            label="安装包"
            onClick={() => setView("loaders")}
          />
        </SideSection>

        <SideSection title="资源" className="nav-sub">
          {resourceKinds.map((item) => (
            <SideButton
              key={item.id}
              active={view === "browse" && kind === item.id}
              icon={item.icon}
              label={item.label}
              onClick={() => {
                setKind(item.id);
                setView("browse");
              }}
            />
          ))}
        </SideSection>

        <SideSection title="安装包" className="nav-sub">
          {loaderEntries.map((item) => (
            <SideButton
              key={item.id}
              active={view === "loaders" && loaderFocus === item.id}
              icon={item.icon}
              label={item.label}
              hint={item.short}
              onClick={() => {
                setLoaderFocus(item.id);
                setView("loaders");
              }}
            />
          ))}
        </SideSection>

        <SideSection title="管理">
          <SideButton
            active={view === "instances"}
            icon={Boxes}
            label="游戏实例"
            count={instances.length}
            onClick={() => setView("instances")}
          />
          <SideButton
            active={view === "music"}
            icon={Music2}
            label="音乐舱"
            onClick={() => setView("music")}
          />
          <SideButton
            active={view === "changelog"}
            icon={ScrollText}
            label="更新内容"
            onClick={() => setView("changelog")}
          />
          <SideButton
            active={view === "settings"}
            icon={Settings2}
            label="设置"
            onClick={() => setView("settings")}
          />
        </SideSection>

        <div className="sidebar-bottom">
          <button className="account-card" onClick={() => setView("instances")}>
            <div className="avatar">A</div>
            <div className="account-copy">
              <strong>{activeInstance?.name ?? "未选择实例"}</strong>
              <small>
                {activeInstance
                  ? `${activeInstance.minecraft_version} · ${loaderLabel(activeInstance.loader)}`
                  : "创建实例后即可安装资源"}
              </small>
            </div>
            <ChevronRight size={16} />
          </button>
        </div>
      </aside>

      <main className="main-content">
        <header className="topbar">
          <div>
            <span className="eyebrow">AURORA / {view.toUpperCase()}</span>
            <h1>{titles[view]}</h1>
          </div>
          <div className="top-actions">
            {sakura && (
              <button
                className="icon-button"
                onClick={() => void refreshSakura()}
                title="换一张背景（随机二次元图）"
              >
                <ImageIcon size={18} />
              </button>
            )}
            {instances.length > 0 && (
              <select
                className="instance-select"
                value={activeId}
                onChange={(event) => setActiveId(event.target.value)}
              >
                {instances.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.name} · {item.minecraft_version}
                  </option>
                ))}
              </select>
            )}
            <button
              className="icon-button"
              onClick={toggleTheme}
              title={resolveTheme(settings.ui_theme || "dark") === "light" ? "切换到深色主题" : "切换到亮色主题"}
            >
              {resolveTheme(settings.ui_theme || "dark") === "light" ? <Moon size={18} /> : <Sun size={18} />}
            </button>
            <button className="icon-button" onClick={() => setView("settings")} title="设置">
              <Settings2 size={18} />
            </button>
            <button className="primary-button" onClick={() => setShowCreate(true)}>
              <Plus size={17} /> 新建实例
            </button>
          </div>
        </header>

        {info?.region_locked && (
          <div className="region-banner">
            <ShieldCheck size={16} />
            此发行版在你所在地区不提供资源下载，浏览与实例管理不受影响。
          </div>
        )}

        {notice && (
          <div className="notice">
            <span>{notice}</span>
            <button onClick={() => setNotice("")}>
              <X size={15} />
            </button>
          </div>
        )}

        {view === "home" && (
          <Home
            info={info}
            instances={instances}
            active={activeInstance}
            manifest={manifest}
            javaCount={javaCount}
            onBrowse={(nextKind) => {
              setKind(nextKind);
              setView("browse");
            }}
            onInstances={() => setView("instances")}
            onCreate={() => setShowCreate(true)}
            onLoaders={(id) => {
              setLoaderFocus(id);
              setView("loaders");
            }}
          />
        )}

        {view === "browse" && (
          <Browse
            kind={kind}
            setKind={setKind}
            instances={instances}
            activeId={activeId}
            setActiveId={setActiveId}
            manifest={manifest}
            info={info}
            onNotice={setNotice}
            onOpenExternal={openExternal}
            onOpenSettings={() => setView("settings")}
          />
        )}

        {view === "instances" && (
          <Instances
            instances={instances}
            activeId={activeId}
            setActiveId={setActiveId}
            manifest={manifest}
            onRefresh={refreshInstances}
            onNotice={setNotice}
            onCreate={() => setShowCreate(true)}
          />
        )}

        {view === "loaders" && (
          <Loaders
            focus={loaderFocus}
            setFocus={setLoaderFocus}
            instances={instances}
            activeId={activeId}
            manifest={manifest}
            onNotice={setNotice}
            onOpenExternal={openExternal}
            onCreate={() => setShowCreate(true)}
            onRefresh={refreshInstances}
          />
        )}

        {view === "music" && <MusicDeck onNotice={setNotice} />}

        {view === "changelog" && (
          <ChangelogPage currentVersion={info?.version ?? ""} onNotice={setNotice} />
        )}

        {view === "settings" && (
          <SettingsPage
            info={info}
            settings={settings}
            sakura={sakura}
            onSave={saveSettings}
            onRefreshSakura={refreshSakura}
            onRefreshInfo={refreshInfo}
            onNotice={setNotice}
          />
        )}
      </main>

      {showCreate && (
        <CreateInstance
          manifest={manifest}
          onClose={() => setShowCreate(false)}
          onNotice={setNotice}
          onCreated={async (instance) => {
            await refreshInstances();
            setActiveId(instance.id);
            setShowCreate(false);
            setView("instances");
            setNotice("实例已创建，目录已隔离");
          }}
        />
      )}
    </div>
  );
}

function SideSection({
  title,
  className,
  children,
}: {
  title?: string;
  className?: string;
  children: ReactNode;
}) {
  return (
    <div className={className ? `side-section ${className}` : "side-section"}>
      {title ? <span className="side-title">{title}</span> : null}
      {children}
    </div>
  );
}

function SideButton({
  active,
  icon: Icon,
  label,
  hint,
  count,
  onClick,
}: {
  active: boolean;
  icon: Icon;
  label: string;
  hint?: string;
  count?: number;
  onClick: () => void;
}) {
  return (
    <button className={`side-button ${active ? "active" : ""}`} onClick={onClick}>
      <Icon size={16} />
      <span>{label}</span>
      {hint && <em>{hint}</em>}
      {count !== undefined && <em>{count}</em>}
    </button>
  );
}

function Home({
  info,
  instances,
  active,
  manifest,
  javaCount,
  onBrowse,
  onInstances,
  onCreate,
  onLoaders,
}: {
  info: AppInfo | null;
  instances: Instance[];
  active?: Instance;
  manifest: VersionManifest | null;
  javaCount: number;
  onBrowse: (kind: ResourceKind) => void;
  onInstances: () => void;
  onCreate: () => void;
  onLoaders: (id: LoaderId) => void;
}) {
  return (
    <div className="page-stack">
      <section className="hero-card">
        <div className="hero-glow" />
        <div className="hero-copy">
          <span className="pill accent">
            <Sparkles size={13} /> AURORA RESOURCE CENTER
          </span>
          <h2>
            找到想玩的，
            <br />
            <span>然后一键开始。</span>
          </h2>
          <p>自动预加载热门模组、光影、材质与整合包，按版本和加载器筛选，安装到独立实例。</p>
          <div className="hero-actions">
            <button className="primary-button" onClick={active ? onInstances : onCreate}>
              {active ? "查看我的实例" : "创建第一个实例"}
              <ChevronRight size={16} />
            </button>
            <button className="ghost-button" onClick={() => onBrowse("mod")}>
              浏览资源
            </button>
          </div>
        </div>
        <div className="hero-orbit">
          <div className="orbit-ring ring-one" />
          <div className="orbit-ring ring-two" />
          <div className="cube-orbit">✦</div>
        </div>
      </section>

      <div className="stats-grid">
        <Stat label="最新正式版" value={manifest?.latest_release ?? "同步中"} hint="Mojang 官方元数据" icon={Gamepad2} />
        <Stat label="游戏实例" value={String(instances.length)} hint={instances.length ? "每个实例独立目录" : "还没有实例"} icon={Boxes} />
        <Stat label="Java" value={javaCount ? "已检测" : "未找到"} hint={javaCount ? "可用于加载器安装器" : "安装 Java 17+"} icon={Wrench} />
        <Stat
          label="CurseForge"
          value={info?.curseforge_configured ? "已配置" : "未配置"}
          hint={info?.curseforge_configured ? info.curseforge_mode : "Modrinth 仍可用"}
          icon={ShieldCheck}
        />
      </div>

      <section className="section-heading">
        <div>
          <span className="eyebrow">QUICK ACCESS</span>
          <h3>热门资源分类</h3>
        </div>
        <button className="text-button" onClick={() => onBrowse("mod")}>
          查看全部 <ChevronRight size={15} />
        </button>
      </section>

      <div className="quick-grid">
        {resourceKinds.slice(0, 4).map((item) => (
          <button className="quick-card" key={item.id} onClick={() => onBrowse(item.id)}>
            <div className={`quick-icon ${item.id}`}>
              <item.icon size={21} />
            </div>
            <div>
              <strong>{item.label}</strong>
              <small>
                {item.id === "mod"
                  ? "社区热门模组"
                  : item.id === "modpack"
                    ? "完整体验整合"
                    : item.id === "datapack"
                      ? "扩展世界玩法"
                      : "替换视觉风格"}
              </small>
            </div>
            <ChevronRight size={16} />
          </button>
        ))}
      </div>

      <section className="section-heading">
        <div>
          <span className="eyebrow">INSTALLERS</span>
          <h3>加载器入口</h3>
        </div>
        <button className="text-button" onClick={() => onLoaders("fabric")}>
          查看全部 <ChevronRight size={15} />
        </button>
      </section>
      <div className="quick-grid">
        {loaderEntries.slice(4, 8).map((item) => (
          <button className="quick-card" key={item.id} onClick={() => onLoaders(item.id)}>
            <div className="quick-icon loader">
              <item.icon size={20} />
            </div>
            <div>
              <strong>{item.label}</strong>
              <small>{item.short}</small>
            </div>
            <ChevronRight size={16} />
          </button>
        ))}
      </div>

      {instances.length > 0 && (
        <>
          <section className="section-heading">
            <div>
              <span className="eyebrow">YOUR INSTANCES</span>
              <h3>最近实例</h3>
            </div>
            <button className="text-button" onClick={onInstances}>
              管理 <ChevronRight size={15} />
            </button>
          </section>
          <div className="mini-instance-grid">
            {instances.slice(0, 3).map((instance) => (
              <button className="mini-instance" key={instance.id} onClick={onInstances}>
                <div className="mini-cover">✦</div>
                <div>
                  <strong>{instance.name}</strong>
                  <small>
                    {instance.minecraft_version} · {loaderLabel(instance.loader)}
                  </small>
                </div>
                <ChevronRight size={15} />
              </button>
            ))}
          </div>
        </>
      )}
    </div>
  );
}

function Stat({ label, value, hint, icon: Icon }: { label: string; value: string; hint: string; icon: Icon }) {
  return (
    <div className="stat-card">
      <div className="stat-icon">
        <Icon size={18} />
      </div>
      <div>
        <span>{label}</span>
        <strong>{value}</strong>
        <small>{hint}</small>
      </div>
    </div>
  );
}

function Browse({
  kind,
  setKind,
  instances,
  activeId,
  setActiveId,
  manifest,
  info,
  onNotice,
  onOpenExternal,
  onOpenSettings,
}: {
  kind: ResourceKind;
  setKind: (kind: ResourceKind) => void;
  instances: Instance[];
  activeId: string;
  setActiveId: (id: string) => void;
  manifest: VersionManifest | null;
  info: AppInfo | null;
  onNotice: (message: string) => void;
  onOpenExternal: (url: string) => void;
  onOpenSettings: () => void;
}) {
  const [query, setQuery] = useState("");
  const [submitted, setSubmitted] = useState("");
  const [source, setSource] = useState("all");
  const [sort, setSort] = useState("downloads");
  const [gameVersion, setGameVersion] = useState("");
  const [loader, setLoader] = useState("");
  const [items, setItems] = useState<DiscoverItem[]>([]);
  const [total, setTotal] = useState(0);
  const [note, setNote] = useState("");
  const [loading, setLoading] = useState(true);
  const [selected, setSelected] = useState<DiscoverItem | null>(null);
  const [favorites, setFavorites] = useState<string[]>(() => {
    try {
      return JSON.parse(localStorage.getItem("aurora.favorites") ?? "[]");
    } catch {
      return [];
    }
  });

  const versions = useMemo(
    () => (manifest?.versions ?? []).filter((item) => item.kind === "release").slice(0, 120),
    [manifest],
  );

  useEffect(() => {
    try {
      localStorage.setItem("aurora.favorites", JSON.stringify(favorites));
    } catch {
      // Ignore storage failures.
    }
  }, [favorites]);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setSelected(null);
    api
      .discover({
        kind,
        source,
        query: submitted,
        gameVersion: gameVersion || undefined,
        loader: loader || undefined,
        sort,
        offset: 0,
        limit: 20,
      })
      .then((page) => {
        if (cancelled) return;
        setItems(page.items);
        setTotal(page.total);
        setNote(page.note ?? "");
      })
      .catch((error) => {
        if (!cancelled) onNotice(String(error));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [kind, source, submitted, gameVersion, loader, sort, onNotice]);

  const loadMore = async () => {
    if (loading) return;
    setLoading(true);
    try {
      const page = await api.discover({
        kind,
        source,
        query: submitted,
        gameVersion: gameVersion || undefined,
        loader: loader || undefined,
        sort,
        offset: items.length,
        limit: 20,
      });
      setItems((current) => [...current, ...page.items]);
      setTotal(page.total);
    } catch (error) {
      onNotice(String(error));
    } finally {
      setLoading(false);
    }
  };

  const toggleFavorite = (item: DiscoverItem) => {
    const key = `${item.source}:${item.id}`;
    setFavorites((current) =>
      current.includes(key) ? current.filter((value) => value !== key) : [...current, key],
    );
  };

  const activeInstance = instances.find((item) => item.id === activeId);

  return (
    <div className="page-stack browse-page">
      {/* 手机侧栏不再列六个资源类目，切换交给这一行 chip；桌面端由 CSS 隐藏，避免两套入口。 */}
      <div className="loader-tabs kind-tabs">
        {resourceKinds.map((item) => (
          <button
            key={item.id}
            className={kind === item.id ? "selected" : ""}
            onClick={() => setKind(item.id)}
          >
            <item.icon size={16} /> {item.label}
          </button>
        ))}
      </div>
      <section className="filter-panel">
        <div className="search-row">
          <div className="search-box">
            <Search size={18} />
            <input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") setSubmitted(query.trim());
              }}
              placeholder={`搜索${kindLabels[kind]}，留空浏览热门内容`}
            />
          </div>
          <button className="primary-button" onClick={() => setSubmitted(query.trim())}>
            <Search size={17} /> 搜索
          </button>
        </div>

        <div className="filter-grid">
          <label className="filter-field">
            来源
            <select value={source} onChange={(event) => setSource(event.target.value)}>
              <option value="all">全部</option>
              <option value="modrinth">Modrinth</option>
              <option value="curseforge">CurseForge</option>
            </select>
          </label>
          <label className="filter-field">
            排序
            <select value={sort} onChange={(event) => setSort(event.target.value)}>
              {sortOptions.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
          </label>
          <label className="filter-field">
            版本
            <select value={gameVersion} onChange={(event) => setGameVersion(event.target.value)}>
              <option value="">任意版本</option>
              {versions.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.id}
                </option>
              ))}
            </select>
          </label>
          <label className="filter-field">
            加载器
            <select value={loader} onChange={(event) => setLoader(event.target.value)}>
              {loaderOptions.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
          </label>
          <button className="icon-button" onClick={() => setSubmitted(query.trim())} title="刷新">
            <RefreshCw size={17} />
          </button>
        </div>

        <div className="filter-footer">
          <span>
            当前实例：{activeInstance ? `${activeInstance.name} · ${activeInstance.minecraft_version}` : "未选择"}
          </span>
          <span>
            {info?.curseforge_configured ? "CurseForge 已配置" : "CurseForge 未配置，仅 Modrinth"}
          </span>
          {!info?.curseforge_configured && (
            <button className="text-button" onClick={onOpenSettings}>
              配置 Key
            </button>
          )}
        </div>
      </section>

      {note && <div className="inline-note">{note}</div>}

      <div className="list-heading">
        <span>
          共 {total.toLocaleString()} 个结果 · 已显示 {items.length}
        </span>
        {loading && <LoaderCircle className="spin" size={16} />}
      </div>

      <section className="resource-list">
        {items.map((item) => (
          <ResourceRow
            key={`${item.source}:${item.id}`}
            item={item}
            favorite={favorites.includes(`${item.source}:${item.id}`)}
            onFavorite={() => toggleFavorite(item)}
            onSelect={() => setSelected(item)}
            onOpen={() => onOpenExternal(item.url)}
          />
        ))}
        {!loading && items.length === 0 && (
          <div className="empty-state">
            <div className="empty-icon">
              <Search size={26} />
            </div>
            <h3>没有找到内容</h3>
            <p>尝试清空搜索词、切换来源，或换一个 Minecraft 版本与加载器。</p>
          </div>
        )}
      </section>

      {items.length < total && (
        <button className="load-more" onClick={() => void loadMore()} disabled={loading}>
          {loading ? <LoaderCircle className="spin" size={16} /> : <RefreshCw size={16} />} 加载更多
        </button>
      )}

      {selected && (
        <FilePanel
          item={selected}
          instances={instances}
          activeId={activeId}
          setActiveId={setActiveId}
          onClose={() => setSelected(null)}
          onNotice={onNotice}
          onOpenExternal={onOpenExternal}
        />
      )}
    </div>
  );
}

function ResourceRow({
  item,
  favorite,
  onFavorite,
  onSelect,
  onOpen,
}: {
  item: DiscoverItem;
  favorite: boolean;
  onFavorite: () => void;
  onSelect: () => void;
  onOpen: () => void;
}) {
  const versions = item.game_versions.slice(0, 3);
  return (
    <article className="resource-row" onClick={onSelect}>
      <div className="resource-icon">
        {item.icon_url ? <img src={item.icon_url} alt="" loading="lazy" /> : <PackageOpen size={24} />}
      </div>
      <div className="resource-main">
        <div className="resource-title">
          <h3>{item.name}</h3>
          {item.precise && <span className="pill mini precise-badge">精准</span>}
          <span className={`source-badge ${item.source.toLowerCase()}`}>{item.source}</span>
        </div>
        <p>{item.description || "暂无简介"}</p>
        <div className="resource-meta">
          <span>
            <Boxes size={13} /> {item.loaders.join(" / ") || "通用"}
          </span>
          <span>
            <Gamepad2 size={13} /> {versions.join(", ") || "全版本"}
            {item.game_versions.length > 3 ? " +" : ""}
          </span>
          <span>
            <Download size={13} /> {formatNumber(item.downloads)}
          </span>
          <span>
            <Clock size={13} /> {formatDate(item.updated)}
          </span>
        </div>
        <div className="chip-row">
          {item.categories.slice(0, 4).map((category) => (
            <span className="chip" key={category}>
              {category}
            </span>
          ))}
        </div>
      </div>
      <div className="resource-actions">
        <button
          className="ghost-button"
          onClick={(event) => {
            event.stopPropagation();
            onSelect();
          }}
        >
          <Download size={15} /> 安装
        </button>
        <button
          className={`icon-button ${favorite ? "favorited" : ""}`}
          title="收藏"
          onClick={(event) => {
            event.stopPropagation();
            onFavorite();
          }}
        >
          <Heart size={16} fill={favorite ? "currentColor" : "none"} />
        </button>
        <button
          className="icon-button"
          title="打开项目页"
          onClick={(event) => {
            event.stopPropagation();
            onOpen();
          }}
        >
          <ExternalLink size={16} />
        </button>
      </div>
    </article>
  );
}

type FileEntry = {
  key: string;
  title: string;
  detail: string;
  modrinth?: ResourceFile;
  curseforge?: CurseForgeFile;
  requiredDeps?: string[];
};

function FilePanel({
  item,
  instances,
  activeId,
  setActiveId,
  onClose,
  onNotice,
  onOpenExternal,
}: {
  item: DiscoverItem;
  instances: Instance[];
  activeId: string;
  setActiveId: (id: string) => void;
  onClose: () => void;
  onNotice: (message: string) => void;
  onOpenExternal: (url: string) => void;
}) {
  const [instanceId, setInstanceId] = useState(activeId || instances[0]?.id || "");
  const [entries, setEntries] = useState<FileEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [showAll, setShowAll] = useState(false);
  const [progress, setProgress] = useState<Record<string, ResourceProgressPayload>>({});
  const [deps, setDeps] = useState<DependencyInfo[]>([]);
  const [depsLoading, setDepsLoading] = useState(false);
  const [depChecked, setDepChecked] = useState<Record<string, boolean>>({});
  const [depStatus, setDepStatus] = useState<Record<string, string>>({});
  const [installedMods, setInstalledMods] = useState<string[]>([]);

  useEffect(() => {
    const unlisten = listen<ResourceProgressPayload>("resource-progress", (event) => {
      setProgress((previous) => ({
        ...previous,
        [event.payload.filename]: event.payload,
      }));
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, []);
  const instance = instances.find((value) => value.id === instanceId);
  const manualOnly = item.kind === "modpack" || item.kind === "world";

  useEffect(() => {
    if (!instance) {
      setEntries([]);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setShowAll(false);
    setDeps([]);
    setDepStatus({});
    const wantDeps = item.source === "Modrinth" && item.kind === "mod";
    setDepsLoading(wantDeps);
    // PCL 式前置检查：先索引实例 mods 目录（含 .jar.disabled），
    // 前置已安装就跳过下载，完全离线也能通过依赖检查。
    setInstalledMods([]);
    api
      .contentList(instance.id, "mod")
      .then((items) => {
        if (!cancelled) setInstalledMods(items.map((m) => m.name));
      })
      .catch(() => {});
    const loaderFilter = item.kind === "mod" ? modrinthLoaderFor(instance.loader) : undefined;
    if (item.source === "Modrinth") {
      api
        .modrinthVersions(item.id, instance.minecraft_version, loaderFilter)
        .then((versions: ResourceVersion[]) => {
          if (cancelled) return;
          const list: FileEntry[] = [];
          for (const version of versions) {
            const file = version.files.find((value) => value.primary) ?? version.files[0];
            if (!file) continue;
            list.push({
              key: `m-${version.id}`,
              title: version.name || version.version_number,
              detail: `${file.filename} · ${formatBytes(file.size)} · ${version.loaders.join(", ") || "universal"}`,
              modrinth: file,
              requiredDeps: (version.dependencies ?? [])
                .filter((d) => d.dependency_type === "required" && d.project_id && d.project_id !== item.id)
                .map((d) => d.project_id),
            });
          }
          setEntries(list);
          // 展示用：取最新兼容版本声明的必需依赖，批量取标题/图标
          if (wantDeps) {
            const ids = Array.from(
              new Set(
                (versions[0]?.dependencies ?? [])
                  .filter((d) => d.dependency_type === "required" && d.project_id && d.project_id !== item.id)
                  .map((d) => d.project_id),
              ),
            );
            if (ids.length > 0) {
              api
                .modrinthDependencySummaries(ids)
                .then((summaries) => {
                  if (cancelled) return;
                  setDeps(summaries);
                  setDepChecked(Object.fromEntries(summaries.map((d) => [d.project_id, true])));
                })
                .catch(() => {})
                .finally(() => {
                  if (!cancelled) setDepsLoading(false);
                });
            } else {
              setDepsLoading(false);
            }
          }
        })
        .catch((error) => {
          if (!cancelled) onNotice(String(error));
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
    } else {
      api
        .curseforgeFiles(
          Number(item.id),
          instance.minecraft_version,
          item.kind === "mod" ? cfLoaderFor(instance.loader) : undefined,
        )
        .then((files) => {
          if (cancelled) return;
          const list: FileEntry[] = files
            .filter((file) => Boolean(file.download_url))
            .map((file) => ({
              key: `c-${file.id}`,
              title: file.display_name || file.file_name,
              detail: `${file.file_name} · ${formatBytes(file.file_length)} · ${file.release_type}${file.mod_loader ? ` · ${file.mod_loader}` : ""}`,
              curseforge: file,
            }));
          setEntries(list);
        })
        .catch((error) => {
          if (!cancelled) onNotice(String(error));
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
          if (!cancelled) setDepsLoading(false);
        });
    }
    return () => {
      cancelled = true;
    };
  }, [item, instance, onNotice]);

  const install = async (entry: FileEntry) => {
    if (!instance) {
      onNotice("请先选择实例");
      return;
    }
    setBusyKey(entry.key);
    let mainOk = false;
    try {
      if (entry.modrinth) {
        if (manualOnly) {
          await api.downloadModrinthFile({ instanceId: instance.id, file: entry.modrinth });
        } else {
          await api.installModrinthFile({
            instanceId: instance.id,
            category: item.kind,
            file: entry.modrinth,
          });
        }
      } else if (entry.curseforge) {
        if (manualOnly) {
          await api.downloadCurseForgeFile({ instanceId: instance.id, file: entry.curseforge });
        } else {
          await api.installCurseForgeFile({
            instanceId: instance.id,
            category: item.kind,
            file: entry.curseforge,
          });
        }
      }
      mainOk = true;
    } catch (error) {
      onNotice(String(error));
      setBusyKey(null);
      return;
    }
    // Modrinth 模组：自动补齐勾选的前置依赖（PCL CE 流程）：
    // 1) 实例 mods 目录已存在同名前缀 jar → 标记「已存在」跳过下载；
    // 2) 缺失的才取与实例匹配的最新文件安装；失败在行内显示具体原因。
    let okCount = 0;
    const failures: string[] = [];
    const norm = (v: string) => v.toLowerCase().replace(/[^a-z0-9]/g, "");
    const installedNorm = installedMods.map((name) => norm(name));
    if (!manualOnly && entry.modrinth && entry.requiredDeps && entry.requiredDeps.length > 0) {
      const loaderFilter = modrinthLoaderFor(instance.loader);
      const ids = entry.requiredDeps.filter((id) => depChecked[id] !== false);
      for (let i = 0; i < ids.length; i++) {
        const id = ids[i];
        const info = deps.find((d) => d.project_id === id);
        const title = info?.title ?? id;
        const slugNorm = norm(info?.slug || "");
        const titleNorm = norm(info?.title || "");
        setDepStatus((s) => ({ ...s, [id]: `检查中 ${i + 1}/${ids.length}` }));
        const existing = installedNorm.find(
          (name) =>
            (slugNorm && name.includes(slugNorm)) ||
            (titleNorm.length >= 6 && name.includes(titleNorm)),
        );
        if (existing) {
          setDepStatus((s) => ({ ...s, [id]: "已存在（跳过）" }));
          okCount++;
          continue;
        }
        setDepStatus((s) => ({ ...s, [id]: `安装中 ${i + 1}/${ids.length}` }));
        try {
          const versions = await api.modrinthVersions(id, instance.minecraft_version, loaderFilter);
          const version = versions[0];
          const file = version?.files.find((f) => f.primary) ?? version?.files[0];
          if (!file) throw new Error("无兼容文件");
          await api.installModrinthFile({ instanceId: instance.id, category: "mod", file });
          setDepStatus((s) => ({ ...s, [id]: "已安装" }));
          okCount++;
        } catch (e) {
          const reason = String(e).slice(0, 60);
          setDepStatus((s) => ({ ...s, [id]: `失败：${reason}` }));
          failures.push(`${title}：${reason}`);
        }
      }
    }
    setBusyKey(null);
    onNotice(
      (manualOnly
        ? "已下载到实例 downloads 目录；整合包/世界自动导入尚未接入"
        : "文件已校验并安装到实例") +
        (entry.requiredDeps && entry.requiredDeps.length > 0
          ? `（前置 ${okCount}/${entry.requiredDeps.filter((id) => depChecked[id] !== false).length} 通过）`
          : "") +
        (failures.length > 0 ? `；前置失败：${failures.join("；")}` : ""),
    );
  };

  const visible = showAll ? entries : entries.slice(0, 15);

  return (
    <div className="drawer-backdrop" onMouseDown={(event) => {
      if (event.target === event.currentTarget) onClose();
    }}>
      <section className="detail-drawer">
        <header className="drawer-head">
          <div className="drawer-project">
            <div className="resource-icon small">
              {item.icon_url ? <img src={item.icon_url} alt="" /> : <PackageOpen size={20} />}
            </div>
            <div>
              <span className="eyebrow">{item.source.toUpperCase()} · {kindLabels[item.kind as ResourceKind] ?? item.kind}</span>
              <h2>{item.name}</h2>
            </div>
          </div>
          <button className="icon-button" onClick={onClose}>
            <X size={17} />
          </button>
        </header>

        <div className="drawer-body">
          <p className="drawer-desc">{item.description || "暂无简介"}</p>

          <div className="drawer-filters">
            <label className="filter-field">
              安装到
              <select
                value={instance?.id ?? ""}
                onChange={(event) => {
                  setInstanceId(event.target.value);
                  setActiveId(event.target.value);
                }}
              >
                <option value="">请选择实例</option>
                {instances.map((value) => (
                  <option key={value.id} value={value.id}>
                    {value.name} · {value.minecraft_version} · {loaderLabel(value.loader)}
                  </option>
                ))}
              </select>
            </label>
            <button className="ghost-button" onClick={() => onOpenExternal(item.url)}>
              <ExternalLink size={15} /> 项目页
            </button>
          </div>

          {!instance && (
            <div className="inline-note">选择一个实例后，才会按它的版本和加载器请求文件。</div>
          )}

          {item.kind === "mod" && item.source === "Modrinth" && (
            <div className="dep-block">
              <div className="dep-title">
                前置依赖
                {depsLoading
                  ? "（获取中…）"
                  : deps.length > 0
                    ? `（${deps.length} 个，安装主文件时自动一并安装）`
                    : instance
                      ? "（无）"
                      : ""}
              </div>
              {deps.map((dep) => (
                <label className="dep-row" key={dep.project_id}>
                  <input
                    type="checkbox"
                    checked={depChecked[dep.project_id] !== false}
                    onChange={(event) =>
                      setDepChecked((s) => ({ ...s, [dep.project_id]: event.target.checked }))
                    }
                  />
                  <span className="dep-icon">
                    {dep.icon_url ? <img src={dep.icon_url} alt="" /> : <PackageOpen size={14} />}
                  </span>
                  <span className="dep-name">
                    <strong>{dep.title}</strong>
                    <small>{dep.description}</small>
                  </span>
                  {depStatus[dep.project_id] && (
                    <small className={depStatus[dep.project_id].startsWith("失败") ? "dep-status dep-fail" : "dep-status"}>
                      {depStatus[dep.project_id]}
                    </small>
                  )}
                </label>
              ))}
            </div>
          )}
          {manualOnly && (
            <div className="inline-note">
              整合包和世界暂不自动导入：文件会下载到实例 downloads 目录，校验来源与哈希后由你手动导入。
            </div>
          )}

          <div className="file-list">
            {loading && (
              <div className="file-loading">
                <LoaderCircle className="spin" size={18} /> 正在获取文件列表
              </div>
            )}
            {!loading && visible.length === 0 && instance && (
              <div className="inline-note">没有与该实例匹配的文件。检查实例版本或加载器。</div>
            )}
            {visible.map((entry) => {
              const fileName = entry.modrinth?.filename ?? entry.curseforge?.file_name ?? "";
              const active = progress[fileName];
              const percent =
                active && active.total > 0
                  ? Math.min(100, Math.round((active.downloaded / active.total) * 100))
                  : null;
              return (
              <div className="file-row" key={entry.key}>
                <div>
                  <strong>{entry.title}</strong>
                  <small>{entry.detail}</small>
                  {busyKey === entry.key && percent !== null && (
                    <div className="download-progress">
                      <div className="progress-track">
                        <div className="progress-fill" style={{ width: `${percent}%` }} />
                      </div>
                      <small>
                        {percent}% · {formatBytes(active.downloaded)}
                        {active.total > 0 ? ` / ${formatBytes(active.total)}` : ""}
                      </small>
                    </div>
                  )}
                </div>
                <button
                  className="ghost-button"
                  disabled={busyKey === entry.key}
                  onClick={() => void install(entry)}
                >
                  {busyKey === entry.key ? (
                    <LoaderCircle className="spin" size={15} />
                  ) : manualOnly ? (
                    "下载"
                  ) : (
                    "安装"
                  )}
                </button>
              </div>
              );
            })}
            {entries.length > 15 && (
              <button className="text-button" onClick={() => setShowAll((value) => !value)}>
                {showAll ? "收起文件列表" : `显示全部 ${entries.length} 个文件`}
              </button>
            )}
          </div>
        </div>
      </section>
    </div>
  );
}

function useLoaderProgress(active: boolean) {
  const [progress, setProgress] = useState<LoaderProgressPayload | null>(null);
  useEffect(() => {
    if (!active) return;
    const unlisten = listen<LoaderProgressPayload>("loader-progress", (event) => {
      setProgress(event.payload);
    });
    return () => {
      void unlisten.then((fn) => fn());
      setProgress(null);
    };
  }, [active]);
  return progress;
}

function LoaderProgressLine({ progress }: { progress: LoaderProgressPayload }) {
  const percent =
    progress.total > 0 ? Math.min(100, Math.round((progress.downloaded / progress.total) * 100)) : null;
  return (
    <div className="download-progress">
      <div className="progress-track">
        <div className="progress-fill" style={{ width: `${percent ?? 0}%` }} />
      </div>
      <small>
        {progress.stage}
        {percent !== null
          ? ` · ${percent}%${progress.total > 0 ? ` · ${formatBytes(progress.downloaded)} / ${formatBytes(progress.total)}` : ""}`
          : ""}
      </small>
    </div>
  );
}

function MultiplayerCard({ onNotice }: { onNotice: (message: string) => void }) {
  const [status, setStatus] = useState<MpStatus | null>(null);
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [log, setLog] = useState<string[]>([]);

  useEffect(() => {
    api.mpStatus().then(setStatus).catch(() => undefined);
    const unlisten = listen<{ line: string }>("mp-log", (event) => {
      setLog((previous) => [...previous.slice(-80), event.payload.line]);
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, []);

  const act = async (action: () => Promise<MpStatus>, key: string, done?: string) => {
    setBusy(key);
    try {
      const next = await action();
      setStatus(next);
      if (done) onNotice(done);
    } catch (error) {
      onNotice(String(error));
    } finally {
      setBusy(null);
    }
  };

  return (
    <section className="settings-card multiplayer-card">
      <div className="settings-heading">
        <div className="setting-icon network">
          <Globe2 size={22} />
        </div>
        <div>
          <h3>联机（EasyTier 虚拟局域网）</h3>
          <p>
            创建房间后对局域网开放世界，朋友用房间码加入并连接你的虚拟 IP；需要管理员权限创建虚拟网卡。
          </p>
        </div>
      </div>
      <div className="settings-actions" style={{ justifyContent: "flex-start" }}>
        <button
          className="primary-button"
          onClick={() => void act(() => api.mpHost(), "host", "房间已创建；把房间码发给朋友")}
          disabled={busy !== null}
        >
          {busy === "host" ? <LoaderCircle className="spin" size={15} /> : <Plus size={15} />} 创建房间
        </button>
        <input
          value={code}
          onChange={(event) => setCode(event.target.value)}
          placeholder="房间码：网络名#密钥"
          spellCheck={false}
        />
        <button
          className="ghost-button"
          onClick={() => void act(() => api.mpJoin(code), "join", "已加入房间，等待分配虚拟 IP")}
          disabled={busy !== null || !code.trim()}
        >
          {busy === "join" ? <LoaderCircle className="spin" size={15} /> : <Play size={15} />} 加入房间
        </button>
        <button
          className="ghost-button"
          onClick={() => void act(() => api.mpStop(), "stop", "联机已停止")}
          disabled={busy !== null}
        >
          停止
        </button>
      </div>
      {status?.running && (
        <div className="mp-status">
          <span className="pill mini">进行中</span>
          <span>
            角色：{status.role === "host" ? "房主" : "客人"} · 房间码{" "}
            <strong>{status.room_code}</strong> · 虚拟 IP：<strong>{status.virtual_ip || "分配中…"}</strong> ·
            已连接节点 {status.peers_connected}
          </span>
          <button
            className="text-button"
            onClick={() => {
              void navigator.clipboard
                ?.writeText(status.room_code)
                .then(() => onNotice("房间码已复制"))
                .catch(() => onNotice("复制失败，请手动选择房间码"));
            }}
          >
            复制房间码
          </button>
        </div>
      )}
      {log.length > 0 && (
        <div className="mp-log">
          {log.slice(-12).map((line, index) => (
            <div key={index}>{line}</div>
          ))}
        </div>
      )}
    </section>
  );
}

/// 手机端进游戏要靠外部运行层：Aurora 是 MIT，FCL / Zalith / Amethyst 都是 copyleft，
/// 内嵌或 fork 会把 APK 变成 GPL，所以这里只写「装哪个、文件在哪、怎么导入」，
/// 外加进程内渲染那条自研路线的进度和探测入口。
function RuntimeGuide({ onNotice }: { onNotice: (text: string) => void }) {
  const [glStatus, setGlStatus] = useState("");
  const [glBusy, setGlBusy] = useState(false);

  const probeGl = async () => {
    setGlBusy(true);
    try {
      const opened = await api.androidGlProbe();
      // 渲染线程每帧歇 700ms 好让截图分辨，等它跑完再读结论。
      await new Promise((resolve) => setTimeout(resolve, 3200));
      const report = (await api.androidGlStatus()) || opened;
      setGlStatus(report);
      onNotice(report);
    } catch (error) {
      onNotice(String(error));
    } finally {
      setGlBusy(false);
    }
  };

  return (
    <div className="content-panel">
      <div className="content-toolbar">
        <span className="eyebrow">ANDROID RUNTIME</span>
        <span className="pill mini compat-risky">需外部运行层</span>
      </div>
      <p className="security-note">
        进程内起 JVM 与渲染 Surface 已在两台真机各自跑通——32 位 Redmi 9A（PowerVR Rogue GE8320）与纯 64 位的
        25102RKBEC（Adreno 840），都是 OpenGL ES 3.2、三帧全部上屏。
        实例上的「进程内启动」把 <b>真 classpath → URLClassLoader → Minecraft 的 main</b> 这条链接上了，
        分阶段结论写进该实例的日志；卡点不在 Rust 侧，而在原生库那一层——Mojang 只发 glibc 的
        <code>.so</code>，所以启动器自带 bionic 组件包并在建 JVM 之前逐颗预检，加上测试机只有 OpenGL ES
        而无桌面 GL 3.3，所以现在真要玩游戏仍要把 <b>.mrpack</b> 交给手机上的运行层。
        <br />
        <b>FCL</b> —— 界面最接近桌面端，GPL，有 32 位包，Redmi 9A 这类机器可用。
        <br />
        <b>Zalith</b> —— FCL 的社区分支，GPL，更新更勤，同样支持 32 位。
        <br />
        <b>Amethyst</b> —— 已归档的 Pojav Launcher 的后继维护版，LGPL。
        <br />
        用法：在实例上点「交给手机运行层」，包会同时写进 <b>下载/Aurora/</b>；装好运行层后在它的整合包导入页选这个文件。
        触屏虚拟按键要装在运行层里（TouchController 模组），启动器无法替它注入。
      </p>
      <div className="content-toolbar">
        <button className="icon-button" onClick={probeGl} disabled={glBusy} title="开一个 SurfaceView，让 Rust 自己建 EGL 画三帧">
          {glBusy ? <LoaderCircle className="spin" size={15} /> : <Play size={15} />} 渲染自测
        </button>
        {glStatus && <span className="content-hint">{glStatus}</span>}
      </div>
    </div>
  );
}

function Instances({
  instances,
  activeId,
  setActiveId,
  manifest,
  onRefresh,
  onNotice,
  onCreate,
}: {
  instances: Instance[];
  activeId: string;
  setActiveId: (id: string) => void;
  manifest: VersionManifest | null;
  onRefresh: () => Promise<void>;
  onNotice: (message: string) => void;
  onCreate: () => void;
}) {
  const [managerFor, setManagerFor] = useState<Instance | null>(null);
  const [logFor, setLogFor] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const remove = async (instance: Instance) => {
    if (!window.confirm(`删除实例「${instance.name}」及其目录？此操作不可撤销。`)) return;
    try {
      await api.deleteInstance(instance.id);
      await onRefresh();
      onNotice("实例已删除");
    } catch (error) {
      onNotice(String(error));
    }
  };

  const open = async (instance: Instance) => {
    try {
      await api.openInstance(instance.id);
    } catch (error) {
      onNotice(String(error));
    }
  };

  const launch = async (instance: Instance) => {
    setBusy(instance.id);
    try {
      const status = await api.launchStatus(instance.id);
      if (status === "running" || status === "preparing") {
        await api.killInstance(instance.id);
        onNotice("已发送停止指令");
        return;
      }
      setLogFor(instance.id);
      await api.launchInstance(instance.id);
      onNotice("正在启动游戏，日志面板已打开");
    } catch (error) {
      onNotice(String(error));
    } finally {
      setBusy(null);
    }
  };

  const handoff = async (instance: Instance) => {
    setBusy(instance.id);
    try {
      const result = await api.handoffInstancePack(instance.id);
      onNotice(
        result.launched
          ? `已交给手机运行层：${result.message}（${result.files} 个文件，${formatSize(result.size)}）`
          : `${result.message}（${result.files} 个文件，${formatSize(result.size)}）`,
      );
    } catch (error) {
      onNotice(String(error));
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="page-stack">
      <MultiplayerCard onNotice={onNotice} />
      <section className="section-heading">
        <div>
          <span className="eyebrow">ISOLATED INSTANCES</span>
          <h3>{instances.length ? `${instances.length} 个游戏实例` : "还没有游戏实例"}</h3>
          <p className="section-subtitle">
            每个实例拥有独立的 mods、资源包、光影、世界、日志与 game 目录；共享目录只复用只读的 assets/libraries。
          </p>
        </div>
        <button className="primary-button" onClick={onCreate}>
          <Plus size={17} /> 新建实例
        </button>
      </section>

      {isAndroid && <RuntimeGuide onNotice={onNotice} />}

      {instances.length === 0 ? (
        <div className="empty-state">
          <div className="empty-icon">
            <Boxes size={27} />
          </div>
          <h3>创建你的第一个实例</h3>
          <p>{manifest ? `当前最新正式版 ${manifest.latest_release}` : "版本列表正在同步"}，为不同版本与加载器建立独立环境。</p>
          <button className="primary-button" onClick={onCreate}>
            <Plus size={17} /> 新建实例
          </button>
        </div>
      ) : (
        <div className="instance-grid">
          {instances.map((instance) => (
            <article className={`instance-card ${activeId === instance.id ? "selected" : ""}`} key={instance.id}>
              <div className="instance-cover">
                <span>{instance.minecraft_version}</span>
                <div className="cover-glyph">✦</div>
                <small>{loaderLabel(instance.loader)}</small>
              </div>
              <div className="instance-body">
                <div className="row-between">
                  <div>
                    <h4>{instance.name}</h4>
                    <p>
                      {loaderLabel(instance.loader)}
                      {instance.loader_version ? ` · ${instance.loader_version}` : ""}
                    </p>
                  </div>
                  {activeId === instance.id && <span className="pill mini">当前</span>}
                </div>
                <div className="instance-meta">
                  <span>
                    <Gamepad2 size={14} /> {instance.minecraft_version}
                  </span>
                  <span>
                    <ShieldCheck size={14} /> {instance.memory_mb} MB
                  </span>
                </div>
                <p className="instance-dir" title={instance.directory}>
                  {instance.directory}
                </p>
                <div className="instance-actions">
                  {isAndroid ? (
                    <>
                      <button
                        className="launch-button"
                        onClick={() => void handoff(instance)}
                        disabled={busy === instance.id}
                        title="打包 .mrpack 并交给已装的外部运行层启动"
                      >
                        {busy === instance.id ? <LoaderCircle className="spin" size={15} /> : <Share2 size={15} />}
                        交给手机运行层
                      </button>
                      <button
                        className="icon-button"
                        onClick={() => void launch(instance)}
                        disabled={busy === instance.id}
                        title="在启动器进程里起 JVM 直接跑这个游戏版本：真 classpath → URLClassLoader → main，分阶段结论写进实例日志"
                      >
                        <Flame size={15} /> 进程内启动
                      </button>
                    </>
                  ) : (
                    <button className="launch-button" onClick={() => void launch(instance)} disabled={busy === instance.id}>
                      {busy === instance.id ? <LoaderCircle className="spin" size={15} /> : <Play size={15} />}
                      启动游戏
                    </button>
                  )}
                  <button className="icon-button" title="实例管理" onClick={() => setManagerFor(instance)}>
                    <Settings2 size={16} />
                  </button>
                  <button className="icon-button" title="打开目录" onClick={() => void open(instance)}>
                    <FolderOpen size={16} />
                  </button>
                  <button className="danger-button" title="删除实例" onClick={() => void remove(instance)}>
                    <Trash2 size={16} />
                  </button>
                </div>
              </div>
            </article>
          ))}
        </div>
      )}

      {managerFor && (
        <InstanceManager
          instance={managerFor}
          onClose={() => setManagerFor(null)}
          onRefresh={onRefresh}
          onNotice={onNotice}
          onLaunch={() => {
            setManagerFor(null);
            void launch(managerFor);
          }}
        />
      )}
      {logFor && <LogPanel instanceId={logFor} onClose={() => setLogFor(null)} />}
    </div>
  );
}

type ManagerTab =
  | "settings"
  | "mod"
  | "shader"
  | "resourcepack"
  | "save"
  | "screenshot"
  | "schematic"
  | "server"
  | "config"
  | "compat";

const managerTabs: { id: ManagerTab; label: string; icon: Icon }[] = [
  { id: "settings", label: "设置", icon: Settings2 },
  { id: "mod", label: "模组", icon: Boxes },
  { id: "shader", label: "光影包", icon: Sparkles },
  { id: "resourcepack", label: "资源包", icon: Layers3 },
  { id: "save", label: "存档", icon: Globe2 },
  { id: "screenshot", label: "截图", icon: ImageIcon },
  { id: "schematic", label: "原理图", icon: MapIcon },
  { id: "server", label: "服务器", icon: ServerIcon },
  { id: "config", label: "配置", icon: FileText },
  { id: "compat", label: "手机兼容", icon: ShieldCheck },
];

function summaryCount(summary: ContentSummary | null, tab: ManagerTab): number | null {
  if (!summary) return null;
  switch (tab) {
    case "mod":
      return summary.mod_count;
    case "shader":
      return summary.shader_count;
    case "resourcepack":
      return summary.resourcepack_count;
    case "save":
      return summary.save_count;
    case "screenshot":
      return summary.screenshot_count;
    case "schematic":
      return summary.schematic_count;
    case "server":
      return summary.server_count;
    default:
      return null;
  }
}

function formatUnix(seconds: number | null | undefined): string {
  if (!seconds) return "-";
  return new Date(seconds * 1000).toLocaleString();
}

function formatSize(bytes: number): string {
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
  if (bytes >= 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${bytes} B`;
}

/* ── 模组更新自动检查：10 分钟缓存 + 并发去重 + 结果广播（实例管理页签徽标同步） ── */
const MOD_UPDATE_CACHE_TTL = 10 * 60 * 1000;
type ModUpdateCacheEntry = { at: number; report: ModUpdateReport };
const modUpdateCache = new Map<string, ModUpdateCacheEntry>();
const modUpdateRequests = new Map<string, Promise<ModUpdateReport>>();
const modUpdateListeners = new Set<(instanceId: string, report: ModUpdateReport | null) => void>();

function publishModUpdateReport(instanceId: string, report: ModUpdateReport | null) {
  if (report) modUpdateCache.set(instanceId, { at: Date.now(), report });
  else modUpdateCache.delete(instanceId);
  for (const listener of modUpdateListeners) listener(instanceId, report);
}

/** 读取模组更新报告：新鲜缓存直接复用；force=true 强制重新向源站查询。 */
function loadModUpdates(instanceId: string, force = false): Promise<ModUpdateReport> {
  const cached = modUpdateCache.get(instanceId);
  if (!force && cached && Date.now() - cached.at < MOD_UPDATE_CACHE_TTL) {
    return Promise.resolve(cached.report);
  }
  const pending = modUpdateRequests.get(instanceId);
  if (pending && !force) return pending;
  let request: Promise<ModUpdateReport>;
  request = api
    .modUpdateCheck(instanceId)
    .then((report) => {
      // 期间若又发起了更新的请求（force 检查），旧结果直接丢弃，不覆盖缓存。
      if (modUpdateRequests.get(instanceId) === request) {
        modUpdateRequests.delete(instanceId);
        publishModUpdateReport(instanceId, report);
      }
      return report;
    })
    .catch((error) => {
      if (modUpdateRequests.get(instanceId) === request) modUpdateRequests.delete(instanceId);
      throw error;
    });
  modUpdateRequests.set(instanceId, request);
  return request;
}

function updateEntryKey(entry: ModUpdateEntry): string {
  return `${entry.source}:${entry.project_id}`;
}

function InstanceManager({
  instance,
  onClose,
  onRefresh,
  onNotice,
  onLaunch,
}: {
  instance: Instance;
  onClose: () => void;
  onRefresh: () => Promise<void>;
  onNotice: (message: string) => void;
  onLaunch: () => void;
}) {
  const [tab, setTab] = useState<ManagerTab>("settings");
  const [summary, setSummary] = useState<ContentSummary | null>(null);
  const [modUpdateCount, setModUpdateCount] = useState<number | null>(null);
  const [java, setJava] = useState(instance.java_path ?? "");
  const [memory, setMemory] = useState(instance.memory_mb);
  const [loaderVersion, setLoaderVersion] = useState(instance.loader_version ?? "");
  const [installLog, setInstallLog] = useState("");
  const [handoffPath, setHandoffPath] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [catalog, setCatalog] = useState<LoaderCatalog | null>(null);
  const [catalogError, setCatalogError] = useState("");
  const [catalogLoading, setCatalogLoading] = useState(false);
  const managerProgress = useLoaderProgress(busy === "loader");

  useEffect(() => {
    if (instance.loader === "vanilla") return;
    let cancelled = false;
    setCatalogLoading(true);
    setCatalogError("");
    api
      .loaderVersions(instance.loader, instance.minecraft_version)
      .then((result) => {
        if (cancelled) return;
        setCatalog(result);
        if (result.versions.length > 0) {
          setLoaderVersion((previous) => (previous.trim() ? previous : result.versions[0]));
        }
      })
      .catch((error) => {
        if (cancelled) return;
        setCatalog(null);
        setCatalogError(String(error));
      })
      .finally(() => {
        if (!cancelled) setCatalogLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [instance.id, instance.loader, instance.minecraft_version]);

  const currentLoaderVersion = instance.loader_version?.trim() ?? "";
  const catalogVersions = catalog?.versions ?? [];
  const latestLoaderVersion = catalogVersions[0] ?? "";
  const loaderOptions = useMemo(() => {
    const list = [...catalogVersions];
    const selected = loaderVersion.trim();
    if (currentLoaderVersion && !list.includes(currentLoaderVersion)) list.unshift(currentLoaderVersion);
    if (selected && !list.includes(selected)) list.unshift(selected);
    return list;
  }, [catalog, instance.loader_version, loaderVersion]);
  const loaderTarget = loaderVersion.trim();
  // LiteLoader / Cleanroom 的安装器固定取官方最新构建，不需要用户选版本。
  const autoVersionLoader = instance.loader === "liteloader" || instance.loader === "cleanroom";
  const loaderDiff = loaderTarget && currentLoaderVersion ? compareLoaderVersions(loaderTarget, currentLoaderVersion) : 0;
  const loaderAction = autoVersionLoader
    ? currentLoaderVersion
      ? "重新安装"
      : `安装 ${loaderLabel(instance.loader)}`
    : !loaderTarget
      ? "自动安装"
      : !currentLoaderVersion
        ? `安装 ${loaderTarget}`
        : loaderDiff === 0
          ? "重新安装"
          : `${loaderDiff > 0 ? "更新" : "降级"}到 ${loaderTarget}`;

  const reloadSummary = async () => {
    try {
      setSummary(await api.contentSummary(instance.id));
    } catch {
      setSummary(null);
    }
  };

  useEffect(() => {
    void reloadSummary();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instance.id]);

  // 打开实例管理就自动检查一次模组更新（10 分钟内复用缓存），在「模组」页签上挂数量徽标。
  useEffect(() => {
    let active = true;
    const apply = (report: ModUpdateReport | null) => {
      if (active) setModUpdateCount(report ? report.updates.length : null);
    };
    const listener = (id: string, report: ModUpdateReport | null) => {
      if (id === instance.id) apply(report);
    };
    modUpdateListeners.add(listener);
    const cached = modUpdateCache.get(instance.id);
    if (cached) apply(cached.report);
    else setModUpdateCount(null);
    loadModUpdates(instance.id)
      .then(apply)
      .catch(() => undefined);
    return () => {
      active = false;
      modUpdateListeners.delete(listener);
    };
  }, [instance.id]);

  const guard = async (key: string, action: () => Promise<void>) => {
    setBusy(key);
    try {
      await action();
    } catch (error) {
      onNotice(String(error));
    } finally {
      setBusy(null);
    }
  };

  const save = () =>
    guard("save", async () => {
      await api.updateInstance({ id: instance.id, javaPath: java.trim(), memoryMb: memory });
      await onRefresh();
      onNotice("实例设置已保存");
    });

  const pickJava = async () => {
    const path = await api.pickJavaFile();
    if (path) setJava(path);
  };

  const installLoader = () =>
    guard("loader", async () => {
      const target = loaderVersion.trim();
      if (!target && !autoVersionLoader) {
        onNotice("请填写加载器版本");
        return;
      }
      setInstallLog("");
      const result = await api.installLoader(instance.id, instance.loader, target);
      setInstallLog(result.log);
      await onRefresh();
      const diff = currentLoaderVersion ? compareLoaderVersions(target, currentLoaderVersion) : 0;
      if (!currentLoaderVersion || diff === 0) {
        onNotice(`加载器安装完成：${result.version_id}`);
      } else {
        onNotice(
          `加载器${diff > 0 ? "已更新" : "已降级"}：${result.version_id}（原 ${currentLoaderVersion}）`,
        );
      }
    });

  const installCompanion = () =>
    guard("companion", async () => {
      const message = await api.aiInstallCompanion(instance.id);
      onNotice(message);
    });

  const importPack = () =>
    guard("pack", async () => {
      const path = await api.pickPackFile();
      if (!path) return;
      const result = await api.importPack(instance.id, path);
      await onRefresh();
      onNotice(
        `已导入 ${result.name}：${result.files} 个文件、${result.overrides} 个覆盖文件` +
          (result.loader ? `；加载器 ${result.loader} ${result.loader_version ?? ""}` : ""),
      );
    });

  const exportPack = () =>
    guard("export", async () => {
      const path = await api.pickExportFile(instance.name);
      if (!path) return;
      const result = await api.exportPack(instance.id, path);
      onNotice(`整合包已导出：${result}`);
    });

  const handoff = () =>
    guard("handoff", async () => {
      const result = await api.handoffInstancePack(instance.id);
      setHandoffPath(result.path);
      onNotice(`${result.message}（${result.files} 个文件，${formatSize(result.size)}）`);
    });

  const reshare = () =>
    guard("reshare", async () => {
      const result = await api.handoffShareFile(handoffPath);
      onNotice(result.message);
    });

  const tabs = managerTabs.map((item) => ({
    ...item,
    count: summaryCount(summary, item.id),
  }));

  return (
    <div
      className="modal-backdrop"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div className="modal wide manager-modal">
        <div className="modal-top">
          <span>{instance.name} · 实例管理</span>
          <button className="icon-button" onClick={onClose}>
            <X size={17} />
          </button>
        </div>
        <div className="manager-tabs">
          {tabs.map((item) => (
            <button
              key={item.id}
              className={`manager-tab ${tab === item.id ? "active" : ""}`}
              onClick={() => setTab(item.id)}
            >
              <item.icon size={14} />
              {item.label}
              {item.count !== null && <span className="tab-count">{item.count}</span>}
              {item.id === "mod" && modUpdateCount ? (
                <span className="tab-update-badge" title={`自动检查：${modUpdateCount} 个模组有新版本`}>
                  更新 {modUpdateCount}
                </span>
              ) : null}
            </button>
          ))}
        </div>

        {tab === "settings" && (
          <div className="form-stack manager-scroll">
            <div className="two-columns">
              <label className="field-label">
                Java 路径
                <div className="inline-field">
                  <input
                    value={java}
                    onChange={(event) => setJava(event.target.value)}
                    placeholder="留空自动检测 Java 17/21"
                  />
                  <button className="ghost-button" onClick={() => void pickJava()}>
                    浏览
                  </button>
                </div>
              </label>
              <label className="field-label">
                内存 (MB)
                <input
                  type="number"
                  min={512}
                  max={32768}
                  value={memory}
                  onChange={(event) => setMemory(Number(event.target.value))}
                />
              </label>
            </div>
            <p className="security-note">
              启动版本：{instance.launch_version_id ?? instance.minecraft_version} · 目录：{instance.directory}
            </p>

            <div className="settings-actions">
              <button className="ghost-button" onClick={onLaunch}>
                <Play size={15} /> 启动
              </button>
              <button className="primary-button" onClick={() => void save()} disabled={busy === "save"}>
                {busy === "save" ? <LoaderCircle className="spin" size={15} /> : <Check size={15} />} 保存设置
              </button>
            </div>

            {instance.loader !== "vanilla" && (
              <section className="manager-section">
                <h4>加载器版本 · {loaderLabel(instance.loader)}</h4>
                <p className="security-note">
                  当前版本：{instance.loader_version || "未记录"} · 游戏版本：{instance.minecraft_version}
                  {latestLoaderVersion ? ` · 最新版本：${latestLoaderVersion}` : ""}
                  {catalogLoading ? " · 正在获取版本列表…" : ""}
                </p>
                <div className="inline-field">
                  {!autoVersionLoader &&
                    (loaderOptions.length > 0 ? (
                      <select
                        value={loaderVersion}
                        onChange={(event) => setLoaderVersion(event.target.value)}
                      >
                        {loaderOptions.map((value) => (
                          <option key={value} value={value}>
                            {value}
                            {value === currentLoaderVersion ? "（当前）" : ""}
                            {value === latestLoaderVersion && value !== currentLoaderVersion
                              ? "（最新）"
                              : ""}
                          </option>
                        ))}
                      </select>
                    ) : (
                      <input
                        value={loaderVersion}
                        onChange={(event) => setLoaderVersion(event.target.value)}
                        placeholder={`${loaderLabel(instance.loader)} 版本，例如 0.16.0 / 47.4.0`}
                      />
                    ))}
                  <button
                    className="ghost-button"
                    onClick={() => void installLoader()}
                    disabled={busy === "loader"}
                  >
                    {busy === "loader" ? <LoaderCircle className="spin" size={15} /> : <Download size={15} />}{" "}
                    {loaderAction}
                  </button>
                </div>
                {catalogError && (
                  <p className="security-note">
                    版本列表获取失败（{catalogError}），可直接输入版本号安装。
                  </p>
                )}
                {busy === "loader" && managerProgress && <LoaderProgressLine progress={managerProgress} />}
                <div className="inline-field">
                  <button
                    className="ghost-button"
                    onClick={() => void installCompanion()}
                    disabled={busy === "companion"}
                  >
                    {busy === "companion" ? <LoaderCircle className="spin" size={15} /> : <Sparkles size={15} />} 安装 AI
                    伙伴（Fabric 1.21.x）
                  </button>
                </div>
                <p className="security-note">
                  {isAndroid
                    ? "手机里没有 Java：Fabric / LegacyFabric 直接取官方 meta 的版本清单装入本实例，不需要安装器；Forge / NeoForge / Cleanroom / OptiFine 依赖 Java，暂时装不了。装完后用「交给手机运行层」交接给外部运行层。"
                    : "升级或降级都用官方无头安装器把所选版本装入本实例，完成后启动版本自动切换；旧版本文件保留，可随时切回。OptiFine 版本列表来自官网；LiteLoader 与 Cleanroom 固定安装官方最新构建；LabyMod 请从官方页面手动导入。"}
                </p>
                {installLog && <pre className="installer-log">{installLog}</pre>}
              </section>
            )}

            <section className="manager-section">
              <h4>整合包与世界</h4>
              <div className="manager-actions">
                {isAndroid ? (
                  <>
                    <button className="ghost-button" onClick={() => void handoff()} disabled={busy === "handoff"}>
                      {busy === "handoff" ? <LoaderCircle className="spin" size={15} /> : <Share2 size={15} />} 交给手机运行层
                    </button>
                    {handoffPath && (
                      <button className="ghost-button" onClick={() => void reshare()} disabled={busy === "reshare"}>
                        {busy === "reshare" ? <LoaderCircle className="spin" size={15} /> : <RefreshCw size={15} />} 重新分享
                      </button>
                    )}
                  </>
                ) : (
                  <>
                    <button className="ghost-button" onClick={() => void importPack()} disabled={busy === "pack"}>
                      {busy === "pack" ? <LoaderCircle className="spin" size={15} /> : <PackageOpen size={15} />} 导入整合包
                    </button>
                    <button className="ghost-button" onClick={() => void exportPack()} disabled={busy === "export"}>
                      {busy === "export" ? <LoaderCircle className="spin" size={15} /> : <Download size={15} />} 导出整合包
                    </button>
                  </>
                )}
              </div>
              <p className="security-note">
                {isAndroid
                  ? "Aurora 是 MIT，FCL / Zalith / Amethyst 都是 GPL / LGPL，不能内嵌进 APK，所以这里只「导出 + 交接」：打包成 .mrpack 后用系统 ACTION_VIEW 交给已装的运行层，同时在「下载/Aurora/」留一份，手机里没装运行层时也能手动导入。触屏虚拟按键要注入到运行层自己的渲染 Surface，请在运行层里装 TouchController 模组。"
                  : "支持 .mrpack 与 CurseForge zip 导入；导出为 .mrpack，本地 mod 放入 overrides/mods。世界的导入/备份在「存档」页。"}
              </p>
            </section>
          </div>
        )}

        {(tab === "mod" || tab === "shader" || tab === "resourcepack" || tab === "schematic") && (
          <ContentPanel instanceId={instance.id} kind={tab} onNotice={onNotice} onChanged={() => void reloadSummary()} />
        )}
        {tab === "save" && <SavesPanel instanceId={instance.id} onNotice={onNotice} onChanged={() => void reloadSummary()} />}
        {tab === "screenshot" && (
          <ScreenshotsPanel instanceId={instance.id} onNotice={onNotice} onChanged={() => void reloadSummary()} />
        )}
        {tab === "server" && <ServersPanel instanceId={instance.id} onNotice={onNotice} onChanged={() => void reloadSummary()} />}
        {tab === "config" && <ConfigPanel instanceId={instance.id} onNotice={onNotice} />}
        {tab === "compat" && <CompatPanel instanceId={instance.id} onNotice={onNotice} />}
      </div>
    </div>
  );
}

const verdictLabel: Record<CompatReport["verdict"], string> = {
  ready: "可直接用",
  rewritable: "可自动转换",
  risky: "需运行层配合",
};

/** 把本机探针结果压成一行，避免在 JSX 里堆一长串模板字面量。 */
function probeSummary(probe: DeviceProbe) {
  const abi =
    probe.abi === "arm64" ? "64 位 arm64" : probe.abi === "armv7" ? "32 位 armv7" : probe.abi;
  const parts = [
    abi,
    probe.apiLevel > 0 ? `Android API ${probe.apiLevel}` : "",
    `${probe.cpuCores} 核`,
    probe.ramTotalMib > 0 ? `${Math.round(probe.ramTotalMib / 1024)} GB` : "",
    probe.gpuHint,
    `SELinux ${probe.selinux}`,
    probe.model,
  ];
  return parts.filter(Boolean).join(" · ");
}

function CompatPanel({
  instanceId,
  onNotice,
}: {
  instanceId: string;
  onNotice: (message: string) => void;
}) {
  const [reports, setReports] = useState<CompatReport[] | null>(null);
  const [outcomes, setOutcomes] = useState<CompatOutcome[] | null>(null);
  const [configEdits, setConfigEdits] = useState<ConfigAdjust[] | null>(null);
  const [busy, setBusy] = useState(true);
  const [keepBackup, setKeepBackup] = useState(true);
  const [plan, setPlan] = useState<CompatMod[] | null>(null);
  const [probe, setProbe] = useState<DeviceProbe | null>(null);
  const [runtime, setRuntime] = useState<AndroidRuntimeStatus | null>(null);
  const [boot, setBoot] = useState<AndroidBootReport | null>(null);
  const [runtimeBusy, setRuntimeBusy] = useState<"install" | "boot" | null>(null);
  const [runtimeProgress, setRuntimeProgress] = useState<ResourceProgressPayload | null>(null);

  const reload = useCallback(
    async (clearOutcomes = true) => {
      setBusy(true);
      try {
        // 建议清单失败不影响体检结果，手机端 GPU 差异大，这只是可选优化项。
        const [reports, suggestions] = await Promise.all([
          api.compatScan(instanceId),
          api.compatSuggestions(instanceId).catch(() => [] as CompatMod[]),
        ]);
        setReports(reports);
        setPlan(suggestions);
        if (clearOutcomes) setOutcomes(null);
      } catch (error) {
        setReports([]);
        onNotice(String(error));
      } finally {
        setBusy(false);
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [instanceId],
  );

  useEffect(() => {
    void reload();
  }, [reload]);

  useEffect(() => {
    if (!isAndroid) return;
    api
      .deviceProbe()
      .then(setProbe)
      .catch(() => setProbe(null));
  }, []);

  useEffect(() => {
    if (!isAndroid) return;
    api
      .androidRuntimeStatus()
      .then(setRuntime)
      .catch(() => setRuntime(null));
    const unlisten = listen<ResourceProgressPayload>("resource-progress", (event) => {
      if (event.payload.filename.includes("aurora-android-jre")) {
        setRuntimeProgress(event.payload);
      }
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, []);

  const installRuntime = async () => {
    setRuntimeBusy("install");
    setRuntimeProgress(null);
    try {
      setRuntime(await api.androidRuntimeInstall());
      onNotice("自带运行层已安装");
    } catch (error) {
      onNotice(String(error));
    } finally {
      setRuntimeBusy(null);
      setRuntimeProgress(null);
    }
  };

  const bootSelfTest = async () => {
    setRuntimeBusy("boot");
    try {
      const report = await api.androidRuntimeSelftest();
      setBoot(report);
      onNotice(report.ok ? "进程内 JVM 自检通过" : `自检失败：${report.message}`);
    } catch (error) {
      onNotice(String(error));
    } finally {
      setRuntimeBusy(null);
    }
  };

  const counts = useMemo(() => {
    const acc = { ready: 0, rewritable: 0, risky: 0 };
    for (const item of reports ?? []) acc[item.verdict] += 1;
    return acc;
  }, [reports]);

  const apply = async () => {
    if (!window.confirm("将就地改写 mods/ 里的模组 jar：剔除手机上加载不了的桌面原生库、去掉随之失效的签名，并按 GL 翻译层的限制关掉模组配置里必崩的开关（只改 config/ 里已存在的文件，改前备份）。继续？")) {
      return;
    }
    setBusy(true);
    try {
      const list = await api.compatApply(instanceId, keepBackup);
      const changed = list.filter((item) => item.changed).length;
      const failed = list.filter((item) => item.error).length;
      setOutcomes(list);
      // 配置降级放在改写之后：模组第一次跑起来才会写出 config，这里能改到的文件最全。
      const edits = await api.compatDowngradeConfigs(instanceId, "translated");
      setConfigEdits(edits);
      const tuned = edits.reduce((sum, item) => sum + item.applied.length, 0);
      const configFailed = edits.filter((item) => item.error).length;
      onNotice(
        `已改写 ${changed} 个模组${failed ? `，${failed} 个失败` : ""}` +
          `${tuned ? `；已降级 ${tuned} 项模组配置` : ""}` +
          `${configFailed ? `，${configFailed} 个配置改失败` : ""}`
      );
    } catch (error) {
      onNotice(String(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="content-panel manager-scroll">
      {probe && (
        <div className="content-toolbar">
          <span className="content-hint">{probeSummary(probe)}</span>
          <span className={`pill mini compat-${probe.dlopenOk ? "ready" : "risky"}`}>
            {probe.dlopenOk ? "可进程内起 JVM" : "进程内 JVM 受限"}
          </span>
          <span className={`pill mini compat-${probe.execOk ? "ready" : "risky"}`}>
            {probe.execOk ? "可执行自带程序" : "exec 受限"}
          </span>
        </div>
      )}
      {probe && (
        <p className="security-note">
          {probe.dlopenDetail}
          <br />
          {probe.execDetail}
        </p>
      )}
      {probe?.android && (
        <div className="content-toolbar">
          <span className="content-hint">
            {runtimeProgress
              ? `下载自带运行层 ${Math.round((runtimeProgress.downloaded / Math.max(runtimeProgress.total, 1)) * 100)}%`
              : (runtime?.message ?? "正在读取自带运行层状态…")}
          </span>
          <div className="manager-actions">
            <button
              className="ghost-button"
              onClick={() => void installRuntime()}
              disabled={runtimeBusy !== null || !runtime?.supported}
            >
              {runtimeBusy === "install" ? (
                <LoaderCircle className="spin" size={15} />
              ) : (
                <Download size={15} />
              )}{" "}
              {runtime?.installed ? "重装运行层" : "安装运行层"}
            </button>
            <button
              className="ghost-button"
              onClick={() => void bootSelfTest()}
              disabled={runtimeBusy !== null || !runtime?.installed}
            >
              {runtimeBusy === "boot" ? (
                <LoaderCircle className="spin" size={15} />
              ) : (
                <Play size={15} />
              )}{" "}
              进程内起 JVM 自检
            </button>
          </div>
        </div>
      )}
      {boot && (
        <p className="security-note">
          {boot.message}
          {boot.dlopenDetail && (
            <>
              <br />
              dlopen：{boot.dlopenDetail}
            </>
          )}
          {boot.createDetail && (
            <>
              <br />
              JNI_CreateJavaVM：{boot.createDetail}
            </>
          )}
          {boot.smokeDetail && (
            <>
              <br />
              Java 侧：{boot.smokeDetail}
            </>
          )}
          {boot.ok && (
            <>
              <br />
              java.home：{boot.javaHomeProp} · os.arch {boot.osArch} · {boot.processors} 核 · 堆上限{" "}
              {boot.maxMemoryMib} MiB
            </>
          )}
          {boot.ok && boot.heapBudgetMib > 0 && (
            <>
              <br />
              内存分配：堆 {boot.heapBudgetMib} MiB · native（渲染/纹理）{" "}
              {boot.nativeBudgetMib} MiB · 系统与 App 预留 {boot.reserveBudgetMib} MiB
              {boot.maxMemoryMib > 0 && boot.maxMemoryMib < boot.heapBudgetMib
                ? "（实际堆上限低于预算，说明 ROM 还压了一道）"
                : ""}
            </>
          )}
        </p>
      )}
      <div className="content-toolbar">
        <span className="content-hint">
          {reports === null
            ? "正在体检…"
            : `${reports.length} 个模组：${counts.ready} 可直接用 · ${counts.rewritable} 可自动转换 · ${counts.risky} 有风险`}
        </span>
        <div className="manager-actions">
          <label className="chip" title="改写前把原 jar 备份到 mods/.aurora-compat/">
            <input type="checkbox" checked={keepBackup} onChange={(e) => setKeepBackup(e.target.checked)} />
            保留原件备份
          </label>
          <button className="ghost-button" onClick={() => void reload()} disabled={busy}>
            <RefreshCw size={15} /> 重新体检
          </button>
          <button
            className="primary-button"
            onClick={() => void apply()}
            disabled={busy || (counts.rewritable === 0 && counts.risky === 0)}
          >
            {busy ? <LoaderCircle className="spin" size={15} /> : <ShieldCheck size={15} />} 一键转换
          </button>
        </div>
      </div>

      {configEdits && configEdits.some((item) => item.applied.length > 0 || item.error) && (
        <div className="compat-config-edits">
          {configEdits.map((item) => (
            <p className="security-note" key={item.file}>
              {item.file}：
              {item.applied.length > 0 ? item.applied.join("；") : item.error ?? "无需改动"}
              {item.backup ? `（原件已备份到 ${item.backup}）` : ""}
            </p>
          ))}
        </div>
      )}

      {reports === null ? (
        <div className="content-empty">正在扫描 mods/…</div>
      ) : reports.length === 0 ? (
        <div className="content-empty">这个实例还没有模组</div>
      ) : (
        <div className="content-list">
          {reports.map((report) => {
            const outcome = outcomes?.find((item) => item.file_name === report.file_name);
            return (
              <div className="content-row" key={report.file_name}>
                <div className="content-main">
                  <div className="content-name">
                    {report.file_name}
                    <span className={`pill mini compat-${report.verdict}`}>
                      {verdictLabel[report.verdict]}
                    </span>
                    {report.loader !== "unknown" && <span className="pill mini">{report.loader}</span>}
                    {report.signed && <span className="pill mini">已签名</span>}
                  </div>
                  <div className="content-meta">
                    {(report.blocking_natives.length > 0 || report.natives.length > 0) && (
                      <span>
                        原生库 {report.natives.length}（手机端不可用 {report.blocking_natives.length}）
                      </span>
                    )}
                    {report.awt.length > 0 && <span>AWT/Swing 界面 {report.awt.length}</span>}
                    {report.desktop_input.length > 0 && (
                      <span>桌面窗口/输入引用 {report.desktop_input.length}</span>
                    )}
                    {report.mixins.length > 0 && <span>mixin 配置 {report.mixins.length}</span>}
                    {report.declared_versions.length > 0 && <span>{report.declared_versions.join("，")}</span>}
                  </div>
                  {report.actions.length > 0 && (
                    <ul className="compat-actions">
                      {report.actions.slice(0, 4).map((action) => (
                        <li key={action}>{action}</li>
                      ))}
                    </ul>
                  )}
                  {outcome?.changed && (
                    <div className="content-meta">
                      已改写：剔除 {outcome.summary?.dropped_entries.length ?? 0} 项
                      {outcome.summary?.signature_stripped ? "，去签名" : ""}
                      {outcome.backup ? `，备份 ${outcome.backup}` : ""}
                    </div>
                  )}
                  {outcome?.error && <div className="compat-error">{outcome.error}</div>}
                </div>
              </div>
            );
          })}
        </div>
      )}
      {plan !== null && plan.length > 0 && (
        <section className="manager-section">
          <h4>手机端建议补装</h4>
          <div className="chip-row">
            {plan.map((item) => (
              <span className="chip" key={item.query} title={`${item.reason} · ${item.license}`}>
                {item.name} · {item.reason}
              </span>
            ))}
          </div>
          <p className="content-hint">到「资源 → 模组」按上面的名字搜索安装即可（版本要选与本实例一致的）。</p>
        </section>
      )}
      <p className="security-note">
        模组字节码本身不需要「翻译」，卡住手机端的是桌面原生库、AWT 配置界面和 mixin 目标。转换只处理前两类；
        标为「需运行层配合」的模组依赖触屏输入替身，改写后仍可能在手机上崩溃，可用「保留原件备份」回滚。
      </p>
    </div>
  );
}

function ContentPanel({
  instanceId,
  kind,
  onNotice,
  onChanged,
}: {
  instanceId: string;
  kind: "mod" | "shader" | "resourcepack" | "schematic";
  onNotice: (message: string) => void;
  onChanged: () => void;
}) {
  const [items, setItems] = useState<ContentItem[] | null>(null);
  const [metas, setMetas] = useState<Record<string, ModMeta>>({});
  const [filter, setFilter] = useState("");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [sort, setSort] = useState<"name" | "enabled" | "update">("name");
  const [busy, setBusy] = useState<string | null>(null);
  const [updateReport, setUpdateReport] = useState<ModUpdateReport | null>(null);
  const updateReportRef = useRef<ModUpdateReport | null>(null);
  const [selectedUpdates, setSelectedUpdates] = useState<Set<string>>(new Set());
  const [updateCheckedAt, setUpdateCheckedAt] = useState<number | null>(null);
  const [updateAutoError, setUpdateAutoError] = useState("");
  const [updateCheckBusy, setUpdateCheckBusy] = useState(false);
  const [upgrading, setUpgrading] = useState<string | null>(null);
  const [upgradeProgress, setUpgradeProgress] = useState<Record<string, ResourceProgressPayload>>({});
  const [backups, setBackups] = useState<ModBackupInfo[]>([]);
  const [selectedBackups, setSelectedBackups] = useState<Set<string>>(new Set());
  const [rollbackBusy, setRollbackBusy] = useState(false);
  const [rollbackNotice, setRollbackNotice] = useState("");
  const updates = updateReport?.updates ?? [];

  useEffect(() => {
    if (kind !== "mod") return;
    const unlisten = listen<ResourceProgressPayload>("resource-progress", (event) => {
      setUpgradeProgress((previous) => ({
        ...previous,
        [event.payload.filename]: event.payload,
      }));
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, [kind]);

  const reload = async () => {
    setSelected(new Set());
    try {
      setItems(await api.contentList(instanceId, kind));
    } catch (error) {
      setItems([]);
      onNotice(String(error));
    }
    if (kind === "mod") {
      // 元数据解析失败不影响列表展示，退化为文件名。
      api
        .modMetadata(instanceId)
        .then(setMetas)
        .catch(() => setMetas({}));
    }
  };

  const reloadBackups = () => {
    if (kind !== "mod") {
      setBackups([]);
      return;
    }
    api
      .modBackups(instanceId)
      .then((list) => {
        setBackups(list);
        setSelectedBackups(
          (previous) =>
            new Set(
              [...previous].filter((id) => list.some((item) => item.id === id && !item.rolled_back)),
            ),
        );
      })
      .catch(() => setBackups([]));
  };

  const applyUpdateReport = (report: ModUpdateReport, resetSelection = true) => {
    updateReportRef.current = report;
    setUpdateReport(report);
    setUpdateCheckedAt(Date.now());
    setUpdateAutoError("");
    if (resetSelection) {
      // 默认勾选所有可直接下载的更新，用户可逐项取消后再「更新所选」。
      setSelectedUpdates(
        new Set(report.updates.filter((entry) => entry.downloadable).map(updateEntryKey)),
      );
    }
  };

  useEffect(() => {
    updateReportRef.current = null;
    setUpdateReport(null);
    setSelectedUpdates(new Set());
    setUpdateCheckedAt(null);
    setUpdateAutoError("");
    setUpgradeProgress({});
    setBackups([]);
    setSelectedBackups(new Set());
    setRollbackNotice("");
    void reload();
    if (kind !== "mod") return;
    reloadBackups();
    // 自动检查：进入「模组」页就查一次（10 分钟内复用缓存）；失败只在面板里提示，不弹全局通知。
    const cached = modUpdateCache.get(instanceId);
    if (cached) {
      applyUpdateReport(cached.report);
      return;
    }
    let cancelled = false;
    setUpdateCheckBusy(true);
    loadModUpdates(instanceId)
      .then((report) => {
        if (!cancelled) applyUpdateReport(report);
      })
      .catch((error) => {
        if (!cancelled) setUpdateAutoError(String(error));
      })
      .finally(() => {
        if (!cancelled) setUpdateCheckBusy(false);
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instanceId, kind]);

  const remove = (item: ContentItem) =>
    withBusy(setBusy, item.name, async () => {
      if (!window.confirm(`删除「${item.name}」？此操作不可撤销。`)) return;
      await api.contentDelete(instanceId, kind, item.name);
      await reload();
      onChanged();
      onNotice("已删除");
    });

  const toggle = (item: ContentItem) =>
    withBusy(setBusy, item.name, async () => {
      await api.modToggle(instanceId, item.name, !(item.enabled ?? true));
      await reload();
      onChanged();
    });

  const upload = () =>
    withBusy(setBusy, "upload", async () => {
      const source = await api.pickContentFile(kind);
      if (!source) return;
      const name = await api.contentUpload(instanceId, kind, source);
      await reload();
      onChanged();
      onNotice(`已导入 ${name}`);
    });

  // 拖拽导入：按扩展名过滤，逐个复制进对应目录。
  const [dragging, setDragging] = useState(false);
  const dropKinds: Record<string, string[]> = {
    mod: [".jar"],
    shader: [".zip"],
    resourcepack: [".zip"],
    schematic: [".litematic", ".schem", ".schematic", ".nbt"],
  };
  const dropHint = Object.entries(dropKinds)
    .map(([id, exts]) => (id === kind ? exts.join(" / ") : ""))
    .filter(Boolean)[0];

  const handleDrop = async (paths: string[]) => {
    if (!paths.length) return;
    const exts = dropKinds[kind] ?? [];
    const matched = paths.filter((path) => exts.some((ext) => path.toLowerCase().endsWith(ext)));
    const rejected = paths.length - matched.length;
    if (!matched.length) {
      onNotice(`拖入的文件类型不支持，需要 ${exts.join(" / ")}`);
      return;
    }
    setBusy("drop");
    let imported = 0;
    const errors: string[] = [];
    for (const path of matched) {
      try {
        await api.contentUpload(instanceId, kind, path);
        imported += 1;
      } catch (error) {
        errors.push(String(error));
      }
    }
    await reload();
    onChanged();
    setBusy(null);
    const parts: string[] = [];
    if (imported) parts.push(`已导入 ${imported} 个文件`);
    if (rejected) parts.push(`${rejected} 个类型不符已忽略`);
    if (errors.length) parts.push(`失败 ${errors.length}：${errors[0]}`);
    onNotice(parts.join("；"));
  };

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let active = true;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const payload = event.payload;
        if (payload.type === "enter" || payload.type === "over") {
          setDragging(true);
        } else if (payload.type === "leave") {
          setDragging(false);
        } else if (payload.type === "drop") {
          setDragging(false);
          void handleDrop(payload.paths);
        }
      })
      .then((fn) => {
        if (!active) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      active = false;
      unlisten?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instanceId, kind]);

  const labels: Record<string, string> = {
    mod: "模组",
    shader: "光影包",
    resourcepack: "资源包",
    schematic: "原理图",
  };
  const folder = { mod: "mods", shader: "shaderpacks", resourcepack: "resourcepacks", schematic: "schematics" }[kind];

  const keyword = filter.trim().toLowerCase();
  const shown = (items ?? [])
    .filter((item) => {
      if (!keyword) return true;
      const meta = metas[item.name];
      return [item.name, meta?.title, meta?.mod_id, meta?.version, item.level_name]
        .filter(Boolean)
        .some((value) => String(value).toLowerCase().includes(keyword));
    })
    .slice()
    .sort((a, b) => {
      if (kind === "mod" && sort === "update") {
        // 有更新在前；同状态内按显示名排序。
        const rank = (item: ContentItem) => (updateByFile[item.name] ? 0 : 1);
        const diff = rank(a) - rank(b);
        if (diff !== 0) return diff;
      } else if (kind === "mod" && sort === "enabled") {
        // 启用在前；同状态内按显示名排序。
        const rank = (item: ContentItem) => (item.enabled === false ? 1 : 0);
        const diff = rank(a) - rank(b);
        if (diff !== 0) return diff;
      }
      const nameA = (metas[a.name]?.title || a.name).toLowerCase();
      const nameB = (metas[b.name]?.title || b.name).toLowerCase();
      return nameA.localeCompare(nameB);
    });

  const selectable = shown.filter((item) => item.enabled !== null && item.enabled !== undefined);
  const selectedItems = selectable.filter((item) => selected.has(item.name));
  const allSelected = selectable.length > 0 && selectedItems.length === selectable.length;

  const toggleSelect = (name: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return next;
    });
  };

  const toggleSelectAll = () => {
    setSelected(allSelected ? new Set() : new Set(selectable.map((item) => item.name)));
  };

  const bulkToggle = (enable: boolean) =>
    withBusy(setBusy, "bulk", async () => {
      if (!selectedItems.length) return;
      const changed = await api.modToggleMany(instanceId, selectedItems.map((item) => item.name), enable);
      await reload();
      onChanged();
      onNotice(`${enable ? "启用" : "禁用"}了 ${changed} 个模组`);
    });

  const updateByFile: Record<string, ModUpdateEntry> = {};
  for (const entry of updates) {
    for (const name of entry.names) updateByFile[name] = entry;
  }
  const upgradesAvailable = updates.filter((entry) => entry.downloadable);
  const selectedUpgradeEntries = updates.filter(
    (entry) => entry.downloadable && selectedUpdates.has(updateEntryKey(entry)),
  );
  const allDownloadableSelected =
    upgradesAvailable.length > 0 && selectedUpgradeEntries.length === upgradesAvailable.length;

  const checkUpdates = async () => {
    setUpdateCheckBusy(true);
    try {
      const report = await loadModUpdates(instanceId, true);
      applyUpdateReport(report);
      const parts: string[] = [];
      if (report.updates.length) parts.push(`${report.updates.length} 个模组可升级`);
      parts.push(`${report.up_to_date} 个已是最新`);
      if (report.not_found.length) parts.push(`${report.not_found.length} 个未收录`);
      if (report.errors.length) parts.push(`部分来源失败：${report.errors[0]}`);
      onNotice(parts.join(" · "));
    } catch (error) {
      setUpdateAutoError(String(error));
      onNotice(String(error));
    } finally {
      setUpdateCheckBusy(false);
    }
  };

  const toggleUpdateSelected = (entry: ModUpdateEntry) => {
    const key = updateEntryKey(entry);
    setSelectedUpdates((previous) => {
      const next = new Set(previous);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const selectAllUpdates = () =>
    setSelectedUpdates(new Set(upgradesAvailable.map(updateEntryKey)));

  const clearUpdateSelection = () => setSelectedUpdates(new Set());

  /** 从报告/缓存里摘掉一条已升级（或已不存在）的更新，页签徽标随之刷新。 */
  const dropUpdateEntry = (entry: ModUpdateEntry) => {
    const previous = updateReportRef.current;
    if (!previous) return;
    const next: ModUpdateReport = {
      ...previous,
      updates: previous.updates.filter(
        (item) => !(item.project_id === entry.project_id && item.source === entry.source),
      ),
    };
    updateReportRef.current = next;
    setUpdateReport(next);
    publishModUpdateReport(instanceId, next);
    const key = updateEntryKey(entry);
    setSelectedUpdates((prev) => {
      if (!prev.has(key)) return prev;
      const copy = new Set(prev);
      copy.delete(key);
      return copy;
    });
  };

  const upgradeOne = async (entry: ModUpdateEntry, silent = false): Promise<boolean> => {
    setUpgrading(entry.project_id);
    try {
      const result = await api.modUpgrade({
        instanceId,
        names: entry.names,
        source: entry.source,
        projectId: entry.project_id,
        versionId: entry.latest_version_id,
        dependencyIds: entry.dependencies.map((dep) => dep.project_id),
      });
      dropUpdateEntry(entry);
      await reload();
      reloadBackups();
      onChanged();
      if (!silent) {
        const backup = result.backup_dir ? `；旧版已备份到 ${result.backup_dir}` : "";
        const warnings = result.warnings.length ? `；${result.warnings.join("；")}` : "";
        onNotice(`已升级 ${entry.title} → ${result.installed[0] ?? entry.filename}${backup}${warnings}`);
      }
      return true;
    } catch (error) {
      onNotice(`升级 ${entry.title} 失败：${error}`);
      return false;
    } finally {
      setUpgrading(null);
    }
  };

  const upgradeRow = (entry: ModUpdateEntry) => {
    if (!entry.downloadable) {
      onNotice("该模组没有可用的官方下载直链，请到来源站点手动下载");
      return;
    }
    if (upgrading) return;
    if (
      !window.confirm(
        `升级「${entry.title}」：${entry.current_version} → ${entry.latest_version}？\n旧文件会备份到 mods/backup/ 后替换。`,
      )
    ) {
      return;
    }
    void upgradeOne(entry);
  };

  const upgradeSelected = async () => {
    if (!selectedUpgradeEntries.length || upgrading) return;
    const targets = selectedUpgradeEntries;
    const lines = targets.map((entry) => `· ${entry.title}：${entry.current_version} → ${entry.latest_version}`);
    if (
      !window.confirm(
        `将升级所选的 ${targets.length} 个模组（旧文件自动备份到 mods/backup/）：\n${lines.join("\n")}\n\n继续？`,
      )
    ) {
      return;
    }
    let ok = 0;
    const failures: string[] = [];
    for (const entry of targets) {
      const success = await upgradeOne(entry, true);
      if (success) ok += 1;
      else failures.push(entry.title);
    }
    onNotice(
      `已升级所选 ${ok}/${targets.length} 个模组` +
        (failures.length ? `；失败：${failures.slice(0, 3).join("、")}` : ""),
    );
  };

  const pendingBackups = backups.filter((item) => !item.rolled_back);
  const allPendingBackupsSelected =
    pendingBackups.length > 0 && pendingBackups.every((item) => selectedBackups.has(item.id));

  const toggleBackupSelected = (id: string) => {
    setSelectedBackups((previous) => {
      const next = new Set(previous);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const selectAllBackups = () => {
    setSelectedBackups(
      allPendingBackupsSelected ? new Set() : new Set(pendingBackups.map((item) => item.id)),
    );
  };

  const rollbackBackups = async (ids: string[]) => {
    if (!ids.length || rollbackBusy || upgrading) return;
    const chosen = backups.filter((item) => ids.includes(item.id) && !item.rolled_back);
    if (!chosen.length) return;
    const lines = chosen.map((item) => {
      const oldText = item.old_files.join("、");
      const currentText = item.new_files.length
        ? item.new_files.join("、")
        : "未识别到当前对应文件";
      return `· ${new Date(item.created_at * 1000).toLocaleString()}：移除 ${currentText}，恢复 ${oldText}`;
    });
    if (
      !window.confirm(
        `回退 ${chosen.length} 个升级备份？请先关闭游戏，回退会恢复升级前的旧模组文件。\n${lines.join("\n")}\n\n继续？`,
      )
    ) {
      return;
    }
    setRollbackBusy(true);
    setRollbackNotice("");
    try {
      const result = await api.modRollback(
        instanceId,
        chosen.map((item) => item.id),
      );
      await reload();
      reloadBackups();
      onChanged();
      setSelectedBackups(new Set());
      // 版本已变化：清掉旧的更新检查结果并重新检查。
      updateReportRef.current = null;
      setUpdateReport(null);
      setSelectedUpdates(new Set());
      publishModUpdateReport(instanceId, null);
      const parts = [
        `已回退 ${chosen.length} 个升级备份：恢复 ${result.restored.length} 个旧文件，移除 ${result.removed.length} 个新文件`,
      ];
      if (result.warnings.length) parts.push(result.warnings.join("；"));
      const message = parts.join("；");
      setRollbackNotice(message);
      onNotice(message);
      setUpdateCheckBusy(true);
      loadModUpdates(instanceId, true)
        .then((report) => applyUpdateReport(report))
        .catch((error) => setUpdateAutoError(String(error)))
        .finally(() => setUpdateCheckBusy(false));
    } catch (error) {
      const message = `回退失败：${String(error)}`;
      setRollbackNotice(message);
      onNotice(message);
    } finally {
      setRollbackBusy(false);
    }
  };

  return (
    <div className={`content-panel manager-scroll ${dragging ? "drag-target" : ""}`}>
      {dragging && (
        <div className="drop-overlay">
          <Download size={22} />
          <span>松开导入到 {labels[kind]}（{dropHint}）</span>
        </div>
      )}
      <div className="content-toolbar">
        <span className="content-hint">
          {labels[kind]} · {keyword ? `${shown.length}/${items?.length ?? 0}` : (items?.length ?? "…")} 项 · 位于 {folder}/
          {kind === "mod" && (
            <>
              {" · "}
              {updateCheckBusy
                ? "正在自动检查更新…"
                : updateReport
                  ? updates.length > 0
                    ? `发现 ${updates.length} 个可更新` +
                      (updateCheckedAt ? `（${new Date(updateCheckedAt).toLocaleTimeString()} 检查）` : "")
                    : "已是最新" +
                      (updateCheckedAt ? `（${new Date(updateCheckedAt).toLocaleTimeString()} 检查）` : "")
                  : updateAutoError
                    ? "自动检查失败"
                    : "等待检查更新"}
            </>
          )}
        </span>
        <div className="manager-actions">
          <input
            className="content-search"
            value={filter}
            onChange={(event) => setFilter(event.target.value)}
            placeholder={`搜索${labels[kind]}…`}
          />
          {kind === "mod" && (
            <select
              className="content-sort"
              value={sort}
              onChange={(event) => setSort(event.target.value as "name" | "enabled" | "update")}
              title="排序方式"
            >
              <option value="name">按名称</option>
              <option value="enabled">启用优先</option>
              <option value="update">有更新优先</option>
            </select>
          )}
          {kind === "mod" && (
            <button
              className="ghost-button"
              onClick={() => void checkUpdates()}
              disabled={updateCheckBusy || Boolean(upgrading)}
              title="按 Modrinth 与 CurseForge 数据检查已安装模组的更新（进入页面时会自动检查）"
            >
              {updateCheckBusy ? <LoaderCircle className="spin" size={15} /> : <RefreshCw size={15} />} 检查更新
            </button>
          )}
          {(kind === "shader" || kind === "resourcepack" || kind === "schematic") && (
            <button className="ghost-button" onClick={() => void upload()} disabled={busy === "upload"}>
              {busy === "upload" ? <LoaderCircle className="spin" size={15} /> : <Plus size={15} />} 导入文件
            </button>
          )}
          <button
            className="ghost-button"
            onClick={() => {
              void reload();
              reloadBackups();
            }}
          >
            <RefreshCw size={15} /> 刷新
          </button>
          <button className="ghost-button" onClick={() => void api.contentOpenFolder(instanceId, kind)}>
            <FolderOpen size={15} /> 打开目录
          </button>
        </div>
      </div>

      {kind === "mod" && updates.length > 0 && (
        <div className="update-panel">
          <div className="update-panel-head">
            <div className="update-panel-title">
              <ArrowUpCircle size={16} />
              <span>
                发现 {updates.length} 个模组有新版本
                <small>
                  {updateCheckedAt ? ` · 自动检查于 ${new Date(updateCheckedAt).toLocaleTimeString()}` : ""}
                </small>
              </span>
            </div>
            <div className="manager-actions">
              <button
                className="ghost-button small"
                onClick={selectAllUpdates}
                disabled={
                  !upgradesAvailable.length || allDownloadableSelected || Boolean(upgrading) || updateCheckBusy
                }
              >
                <Check size={14} /> 全选
              </button>
              <button
                className="ghost-button small"
                onClick={clearUpdateSelection}
                disabled={!selectedUpgradeEntries.length || Boolean(upgrading) || updateCheckBusy}
              >
                全不选
              </button>
              <button
                className="primary-button small"
                onClick={() => void upgradeSelected()}
                disabled={!selectedUpgradeEntries.length || Boolean(upgrading) || updateCheckBusy}
                title="只升级勾选的模组；需要先关闭游戏"
              >
                {upgrading ? <LoaderCircle className="spin" size={14} /> : <ArrowUpCircle size={14} />} 更新所选 (
                {selectedUpgradeEntries.length})
              </button>
            </div>
          </div>
          <div className="update-list">
            {updates.map((entry) => {
              const key = updateEntryKey(entry);
              const payload = upgradeProgress[entry.filename];
              const percent =
                payload && payload.total > 0
                  ? Math.min(100, Math.round((payload.downloaded / payload.total) * 100))
                  : null;
              return (
                <div className={`update-item ${entry.downloadable ? "" : "manual"}`} key={key}>
                  <input
                    type="checkbox"
                    className="row-check"
                    checked={selectedUpdates.has(key)}
                    disabled={!entry.downloadable || Boolean(upgrading) || updateCheckBusy}
                    onChange={() => toggleUpdateSelected(entry)}
                    title={entry.downloadable ? "勾选后点「更新所选」" : "该文件没有官方直链，需手动下载"}
                  />
                  <div className="update-main">
                    <span className="update-name">
                      {entry.title}
                      <em className={`mod-loader ${entry.source === "modrinth" ? "fabric" : "forge"}`}>
                        {entry.source === "modrinth" ? "Modrinth" : "CurseForge"}
                      </em>
                      <em className="update-version">
                        {entry.current_version} → {entry.latest_version}
                      </em>
                    </span>
                    <span className="update-meta">
                      {entry.names.join("、")}
                      {entry.dependencies.length > 0 &&
                        ` · 自动补齐前置：${entry.dependencies.map((dep) => dep.title).join("、")}`}
                    </span>
                    {upgrading === entry.project_id && (
                      <div className="download-progress">
                        <div className="progress-track">
                          <div className="progress-fill" style={{ width: `${percent ?? 0}%` }} />
                        </div>
                        <small>升级中{percent !== null ? ` · ${percent}%` : "…"}</small>
                      </div>
                    )}
                  </div>
                  <div className="content-actions">
                    {entry.downloadable ? (
                      <button
                        className="ghost-button small"
                        onClick={() => upgradeRow(entry)}
                        disabled={Boolean(upgrading) || updateCheckBusy}
                      >
                        {upgrading === entry.project_id ? (
                          <LoaderCircle className="spin" size={14} />
                        ) : (
                          <ArrowUpCircle size={14} />
                        )}
                        升级
                      </button>
                    ) : (
                      <span className="update-pill manual">需手动下载</span>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}
      {kind === "mod" && backups.length > 0 && (
        <div className="backup-panel">
          <div className="update-panel-head">
            <div className="backup-panel-title">
              <History size={16} />
              <span>
                升级备份（可回退）
                <small>
                  {" "}
                  · 共 {backups.length} 份
                  {pendingBackups.length ? `，${pendingBackups.length} 份可回退` : "，均已回退"}
                </small>
              </span>
            </div>
            <div className="manager-actions">
              <button
                className="ghost-button small"
                onClick={selectAllBackups}
                disabled={!pendingBackups.length || rollbackBusy || Boolean(upgrading)}
              >
                <Check size={14} /> {allPendingBackupsSelected ? "全不选" : "全选可回退"}
              </button>
              <button
                className="primary-button small"
                onClick={() => void rollbackBackups(pendingBackups.map((item) => item.id))}
                disabled={!pendingBackups.length || rollbackBusy || Boolean(upgrading)}
                title="恢复所有升级前的旧模组文件；需要先关闭游戏"
              >
                {rollbackBusy ? <LoaderCircle className="spin" size={14} /> : <RotateCcw size={14} />}{" "}
                全部回退 ({pendingBackups.length})
              </button>
              <button
                className="ghost-button small"
                onClick={() => void rollbackBackups([...selectedBackups])}
                disabled={!selectedBackups.size || rollbackBusy || Boolean(upgrading)}
                title="只回退勾选的备份；需要先关闭游戏"
              >
                {rollbackBusy ? <LoaderCircle className="spin" size={14} /> : <RotateCcw size={14} />}{" "}
                回退所选 ({selectedBackups.size})
              </button>
            </div>
          </div>
          <div className="update-list">
            {backups.map((item) => (
              <div
                className={`update-item backup-item ${item.rolled_back ? "rolled-back" : ""}`}
                key={item.id}
              >
                <input
                  type="checkbox"
                  className="row-check"
                  checked={selectedBackups.has(item.id)}
                  disabled={item.rolled_back || rollbackBusy || Boolean(upgrading)}
                  onChange={() => toggleBackupSelected(item.id)}
                />
                <div className="update-main">
                  <span className="update-name">
                    {new Date(item.created_at * 1000).toLocaleString()}
                    {item.legacy && <em className="update-pill">旧备份 · 自动识别</em>}
                    {item.rolled_back && <em className="update-pill manual">已回退</em>}
                  </span>
                  <span className="update-meta">
                    恢复：{item.old_files.join("、") || "—"}
                    {" · "}
                    移除：
                    {item.new_files.length ? item.new_files.join("、") : "未识别到对应当前文件"}
                    {item.added_dependencies.length > 0 &&
                      ` · 升级时补齐前置：${item.added_dependencies.join("、")}`}
                  </span>
                </div>
                <div className="content-actions">
                  <button
                    className="ghost-button small"
                    onClick={() => void rollbackBackups([item.id])}
                    disabled={item.rolled_back || rollbackBusy || Boolean(upgrading)}
                  >
                    <RotateCcw size={14} /> {item.rolled_back ? "已回退" : "回退"}
                  </button>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}
      {kind === "mod" && rollbackNotice && <div className="update-status">{rollbackNotice}</div>}
      {kind === "mod" && updateAutoError && (
        <div className="update-status error">
          自动检查更新失败：{updateAutoError}
        </div>
      )}

      {kind === "mod" && selectable.length > 0 && (
        <div className="bulk-bar">
          <label className="bulk-select-all">
            <input type="checkbox" checked={allSelected} onChange={toggleSelectAll} />
            已选 {selectedItems.length}/{selectable.length}
          </label>
          <div className="manager-actions">
            <button
              className="ghost-button small"
              disabled={!selectedItems.length || busy === "bulk"}
              onClick={() => void bulkToggle(true)}
            >
              <Eye size={14} /> 批量启用
            </button>
            <button
              className="ghost-button small"
              disabled={!selectedItems.length || busy === "bulk"}
              onClick={() => void bulkToggle(false)}
            >
              <EyeOff size={14} /> 批量禁用
            </button>
            {busy === "bulk" && <LoaderCircle className="spin" size={15} />}
          </div>
        </div>
      )}

      {items === null ? (
        <div className="content-empty">正在读取…</div>
      ) : shown.length === 0 ? (
        <div className="content-empty">{keyword ? "没有匹配的条目" : "暂无内容"}</div>
      ) : (
        <div className="content-list">
          {shown.map((item) => {
            const disabledMod = kind === "mod" && item.enabled === false;
            const meta = metas[item.name];
            const title = meta?.title || item.name;
            const updateEntry = kind === "mod" ? updateByFile[item.name] : undefined;
            const details = [meta?.version, meta?.loader, item.is_dir ? "文件夹" : formatSize(item.size)]
              .filter(Boolean)
              .join(" · ");
            return (
              <div className={`content-row ${disabledMod ? "disabled" : ""}`} key={item.name}>
                {kind === "mod" && item.enabled !== null && item.enabled !== undefined && (
                  <input
                    type="checkbox"
                    className="row-check"
                    checked={selected.has(item.name)}
                    onChange={() => toggleSelect(item.name)}
                  />
                )}
                <div className="content-main">
                  <span className="content-name" title={meta?.description || item.name}>
                    {title}
                    {meta?.loader && <em className={`mod-loader ${meta.loader}`}>{meta.loader}</em>}
                  </span>
                  <span className="content-meta">
                    {title !== item.name && (
                      <>
                        <span className="content-file" title={item.name}>
                          {item.name}
                        </span>
                        {" · "}
                      </>
                    )}
                    {details} · {formatUnix(item.modified)}
                    {updateEntry && (
                      <>
                        {" · "}
                        <em
                          className={`update-pill ${updateEntry.downloadable ? "" : "manual"}`}
                          title={`${updateEntry.source === "modrinth" ? "Modrinth" : "CurseForge"}：${updateEntry.current_version} → ${updateEntry.latest_version}`}
                        >
                          可升级 → {updateEntry.latest_version}
                        </em>
                      </>
                    )}
                  </span>
                  {updateEntry && upgrading === updateEntry.project_id && (() => {
                    const payload = upgradeProgress[updateEntry.filename];
                    const percent =
                      payload && payload.total > 0
                        ? Math.min(100, Math.round((payload.downloaded / payload.total) * 100))
                        : null;
                    return (
                      <div className="download-progress">
                        <div className="progress-track">
                          <div className="progress-fill" style={{ width: `${percent ?? 0}%` }} />
                        </div>
                        <small>升级中{percent !== null ? ` · ${percent}%` : "…"}</small>
                      </div>
                    );
                  })()}
                </div>
                <div className="content-actions">
                  {kind === "mod" && updateEntry && (
                    updateEntry.downloadable ? (
                      <button
                        className="ghost-button small"
                        onClick={() => upgradeRow(updateEntry)}
                        disabled={Boolean(upgrading) || busy === item.name}
                        title={`${updateEntry.source === "modrinth" ? "Modrinth" : "CurseForge"}：${updateEntry.current_version} → ${updateEntry.latest_version}`}
                      >
                        {upgrading === updateEntry.project_id ? (
                          <LoaderCircle className="spin" size={14} />
                        ) : (
                          <ArrowUpCircle size={14} />
                        )}
                        升级
                      </button>
                    ) : (
                      <span className="update-pill manual" title="来源站点没有提供该版本的官方直链">
                        需手动下载
                      </span>
                    )
                  )}
                  {kind === "mod" && item.enabled !== null && item.enabled !== undefined && (
                    <button
                      className="ghost-button small"
                      onClick={() => void toggle(item)}
                      disabled={busy === item.name}
                    >
                      {item.enabled ? <EyeOff size={14} /> : <Eye size={14} />}
                      {item.enabled ? "禁用" : "启用"}
                    </button>
                  )}
                  <button
                    className="danger-button small"
                    onClick={() => void remove(item)}
                    disabled={busy === item.name}
                  >
                    <Trash2 size={14} /> 删除
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

function SavesPanel({
  instanceId,
  onNotice,
  onChanged,
}: {
  instanceId: string;
  onNotice: (message: string) => void;
  onChanged: () => void;
}) {
  const [items, setItems] = useState<ContentItem[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [snapshots, setSnapshots] = useState<WorldSnapshot[]>([]);
  const [expanded, setExpanded] = useState<string | null>(null);

  const reload = async () => {
    try {
      const [worlds, points] = await Promise.all([
        api.contentList(instanceId, "save"),
        api.worldBackups(instanceId).catch(() => [] as WorldSnapshot[]),
      ]);
      setItems(worlds);
      setSnapshots(points);
    } catch (error) {
      setItems([]);
      onNotice(String(error));
    }
  };

  useEffect(() => {
    void reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instanceId]);

  const remove = (item: ContentItem) =>
    withBusy(setBusy, item.name, async () => {
      if (!window.confirm(`删除世界「${item.name}」及其所有数据？此操作不可撤销。`)) return;
      await api.contentDelete(instanceId, "save", item.name);
      await reload();
      onChanged();
      onNotice("世界已删除");
    });

  // 导入与“还原备份”是同一操作：把世界 zip 解到 saves/ 下。
  const importWorld = () =>
    withBusy(setBusy, "import", async () => {
      const path = await api.pickWorldFile();
      if (!path) return;
      const target = await api.importWorld(instanceId, path);
      await reload();
      onChanged();
      onNotice(`世界已导入：${target}`);
    });

  const backup = (item: ContentItem) =>
    withBusy(setBusy, `backup:${item.name}`, async () => {
      const path = await api.pickSaveExport(item.level_name || item.name);
      if (!path) return;
      const detail = await api.exportWorld(instanceId, item.name, path);
      onNotice(`已备份到 ${path}（${detail}）`);
    });

  // 快照失败要提示，但不能把面板卡住：统一走 run() 收口。
  const run = (key: string, action: () => Promise<void>) =>
    void withBusy(setBusy, key, action).catch((error) => onNotice(String(error)));

  const snapshot = (item: ContentItem) =>
    run(`snap:${item.name}`, async () => {
      const point = await api.worldBackupNow(instanceId, item.name);
      await reload();
      setExpanded(item.name);
      onNotice(
        `已为「${item.level_name || item.name}」建立回退点：${point.files} 个文件 / ${formatSize(point.bytes)}`,
      );
    });

  const repair = (item: ContentItem) =>
    run(`repair:${item.name}`, async () => {
      const detail = await api.worldRepair(instanceId, item.name);
      await reload();
      onNotice(detail);
    });

  const restore = (item: ContentItem, point: WorldSnapshot) =>
    run(`restore:${point.id}`, async () => {
      if (
        !window.confirm(
          `把世界「${item.level_name || item.name}」回退到 ${formatUnix(point.created_at)} 的回退点？\n` +
            "当前进度不会删除，会作为损坏副本留在 world-backups/_corrupt/ 里，可手动取回。\n\n继续？",
        )
      )
        return;
      const result = await api.worldRestore(instanceId, item.name, point.id);
      await reload();
      onChanged();
      onNotice(
        `已回退「${result.world}」到 ${formatUnix(result.snapshot_at)} 的回退点（${result.files} 个文件）；` +
          `原目录保留在 ${result.quarantined}`,
      );
    });

  const dropPoint = (point: WorldSnapshot) =>
    run(`drop:${point.id}`, async () => {
      if (!window.confirm(`删除这个回退点？${formatUnix(point.created_at)} · ${formatSize(point.bytes)}`)) return;
      await api.worldBackupDelete(instanceId, point.world, point.id);
      await reload();
      onNotice("回退点已删除");
    });

  const [dragging, setDragging] = useState(false);

  // 拖入世界 zip 视为导入/还原备份。
  const handleDrop = async (paths: string[]) => {
    if (!paths.length) return;
    const zips = paths.filter((path) => path.toLowerCase().endsWith(".zip"));
    if (!zips.length) {
      onNotice("请拖入 .zip 世界压缩包");
      return;
    }
    setBusy("import");
    let imported = 0;
    const errors: string[] = [];
    for (const path of zips) {
      try {
        await api.importWorld(instanceId, path);
        imported += 1;
      } catch (error) {
        errors.push(String(error));
      }
    }
    await reload();
    onChanged();
    setBusy(null);
    const parts: string[] = [];
    if (imported) parts.push(`已导入 ${imported} 个世界`);
    if (errors.length) parts.push(`失败 ${errors.length}：${errors[0]}`);
    onNotice(parts.join("；"));
  };

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let active = true;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const payload = event.payload;
        if (payload.type === "enter" || payload.type === "over") {
          setDragging(true);
        } else if (payload.type === "leave") {
          setDragging(false);
        } else if (payload.type === "drop") {
          setDragging(false);
          void handleDrop(payload.paths);
        }
      })
      .then((fn) => {
        if (!active) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      active = false;
      unlisten?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instanceId]);

  return (
    <div className={`content-panel manager-scroll ${dragging ? "drag-target" : ""}`}>
      {dragging && (
        <div className="drop-overlay">
          <Download size={22} />
          <span>松开导入世界（.zip）</span>
        </div>
      )}
      <div className="content-toolbar">
        <span className="content-hint">
          存档 · {items?.length ?? "…"} 个世界 · 位于 saves/
          {snapshots.length > 0 &&
            ` · ${snapshots.length} 个回退点 · 覆盖约 ${formatSize(
              snapshots.reduce((total, point) => total + point.bytes, 0),
            )} 世界数据`}
        </span>
        <div className="manager-actions">
          <button className="ghost-button" onClick={() => void importWorld()} disabled={busy === "import"}>
            {busy === "import" ? <LoaderCircle className="spin" size={15} /> : <Download size={15} />} 导入 / 还原备份
          </button>
          <button className="ghost-button" onClick={() => void reload()}>
            <RefreshCw size={15} /> 刷新
          </button>
          <button className="ghost-button" onClick={() => void api.contentOpenFolder(instanceId, "save")}>
            <FolderOpen size={15} /> 打开目录
          </button>
        </div>
      </div>

      {items === null ? (
        <div className="content-empty">正在读取…</div>
      ) : items.length === 0 ? (
        <div className="content-empty">暂无存档，可点「导入 / 还原备份」放入世界 zip</div>
      ) : (
        <div className="content-list">
          {items.map((item) => {
            const points = snapshots.filter((point) => point.world === item.name);
            const open = expanded === item.name;
            return (
              <div className="content-block" key={item.name}>
                <div className="content-row">
                  <div className="content-main">
                    <span className="content-name" title={item.name}>
                      {item.level_name || item.name}
                    </span>
                    <span className="content-meta">
                      {item.level_name && item.level_name !== item.name ? `目录 ${item.name} · ` : ""}
                      {formatSize(item.size)} · 最后游玩 {formatUnix(item.last_played ?? item.modified)}
                    </span>
                  </div>
                  <div className="content-actions">
                    <button
                      className="ghost-button small"
                      onClick={() => snapshot(item)}
                      disabled={busy !== null}
                      title="立即把该世界压缩到 world-backups/，随时可回退"
                    >
                      {busy === `snap:${item.name}` ? (
                        <LoaderCircle className="spin" size={14} />
                      ) : (
                        <ShieldCheck size={14} />
                      )}{" "}
                      存回退点
                    </button>
                    <button
                      className={`ghost-button small ${open ? "active" : ""}`}
                      onClick={() => setExpanded(open ? null : item.name)}
                      title="查看/回退该世界的历史快照"
                    >
                      <History size={14} /> 回退点 {points.length}
                    </button>
                    <button
                      className="ghost-button small"
                      onClick={() => repair(item)}
                      disabled={busy !== null}
                      title="level.dat 读不出来时，用同目录的 level.dat_old 回填，不丢进度"
                    >
                      {busy === `repair:${item.name}` ? (
                        <LoaderCircle className="spin" size={14} />
                      ) : (
                        <Wrench size={14} />
                      )}{" "}
                      修复
                    </button>
                    <button
                      className="ghost-button small"
                      onClick={() => void backup(item)}
                      disabled={busy === `backup:${item.name}`}
                    >
                      {busy === `backup:${item.name}` ? (
                        <LoaderCircle className="spin" size={14} />
                      ) : (
                        <Download size={14} />
                      )}{" "}
                      导出
                    </button>
                    <button className="ghost-button small" onClick={() => void api.saveOpen(instanceId, item.name)}>
                      <FolderOpen size={14} /> 打开
                    </button>
                    <button className="danger-button small" onClick={() => void remove(item)} disabled={busy === item.name}>
                      <Trash2 size={14} /> 删除
                    </button>
                  </div>
                </div>
                {open && (
                  <div className="backup-panel">
                    <div className="update-panel-head">
                      <div className="backup-panel-title">
                        <History size={16} />
                        <span>
                          回退点
                          <small> · 共 {points.length} 份，位于 world-backups/，不影响游戏读取</small>
                        </span>
                      </div>
                      <div className="manager-actions">
                        <button
                          className="primary-button small"
                          onClick={() => snapshot(item)}
                          disabled={busy !== null}
                        >
                          {busy === `snap:${item.name}` ? (
                            <LoaderCircle className="spin" size={14} />
                          ) : (
                            <ShieldCheck size={14} />
                          )}{" "}
                          新建回退点
                        </button>
                      </div>
                    </div>
                    {points.length === 0 ? (
                      <div className="update-status">
                        还没有回退点。开启「存档保护」后每次启动前会自动快照，也可现在手动建一个。
                      </div>
                    ) : (
                      <div className="update-list">
                        {points.map((point) => (
                          <div className="update-item backup-item" key={point.id}>
                            <div className="update-main">
                              <span className="update-name">
                                {formatUnix(point.created_at)}
                                <em className="update-pill">
                                  {point.trigger === "manual" ? "手动" : "启动前"}
                                </em>
                              </span>
                              <span className="update-meta">
                                {point.files} 个文件 · {formatSize(point.bytes)}
                              </span>
                            </div>
                            <div className="content-actions">
                              <button
                                className="ghost-button small"
                                onClick={() => restore(item, point)}
                                disabled={busy !== null}
                              >
                                {busy === `restore:${point.id}` ? (
                                  <LoaderCircle className="spin" size={14} />
                                ) : (
                                  <RotateCcw size={14} />
                                )}{" "}
                                回退
                              </button>
                              <button
                                className="danger-button small"
                                onClick={() => dropPoint(point)}
                                disabled={busy !== null}
                              >
                                <Trash2 size={14} /> 删除
                              </button>
                            </div>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

function ScreenshotsPanel({
  instanceId,
  onNotice,
  onChanged,
}: {
  instanceId: string;
  onNotice: (message: string) => void;
  onChanged: () => void;
}) {
  const [items, setItems] = useState<ContentItem[] | null>(null);
  const [thumbs, setThumbs] = useState<Record<string, string>>({});
  const [preview, setPreview] = useState<{ name: string; url: string } | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const cancelRef = useRef(0);

  const reload = async () => {
    cancelRef.current += 1;
    const generation = cancelRef.current;
    try {
      const list = await api.contentList(instanceId, "screenshot");
      setItems(list);
      setThumbs({});
      // 分批加载缩略图，避免一次性 IPC 过重。
      const targets = list.slice(0, 80);
      const batch = 6;
      for (let index = 0; index < targets.length; index += batch) {
        if (cancelRef.current !== generation) return;
        const slice = targets.slice(index, index + batch);
        const loaded = await Promise.all(
          slice.map(async (item) => {
            try {
              return [item.name, await api.imagePreview(instanceId, "screenshot", item.name)] as const;
            } catch {
              return [item.name, ""] as const;
            }
          }),
        );
        if (cancelRef.current !== generation) return;
        setThumbs((prev) => {
          const next = { ...prev };
          for (const [name, url] of loaded) next[name] = url;
          return next;
        });
      }
    } catch (error) {
      setItems([]);
      onNotice(String(error));
    }
  };

  useEffect(() => {
    void reload();
    return () => {
      cancelRef.current += 1;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instanceId]);

  const openPreview = async (item: ContentItem) => {
    try {
      const url = thumbs[item.name] || (await api.imagePreview(instanceId, "screenshot", item.name));
      if (url) setPreview({ name: item.name, url });
    } catch (error) {
      onNotice(String(error));
    }
  };

  const stepPreview = async (delta: number) => {
    if (!preview || !items) return;
    const index = items.findIndex((item) => item.name === preview.name);
    const next = items[index + delta];
    if (index >= 0 && next) await openPreview(next);
  };

  useEffect(() => {
    if (!preview) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setPreview(null);
      if (event.key === "ArrowRight") void stepPreview(1);
      if (event.key === "ArrowLeft") void stepPreview(-1);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [preview, items, thumbs]);

  const remove = (item: ContentItem) =>
    withBusy(setBusy, item.name, async () => {
      if (!window.confirm(`删除截图「${item.name}」？此操作不可撤销。`)) return;
      await api.contentDelete(instanceId, "screenshot", item.name);
      await reload();
      onChanged();
    });

  return (
    <div className="content-panel manager-scroll">
      <div className="content-toolbar">
        <span className="content-hint">截图 · {items?.length ?? "…"} 张 · 位于 screenshots/</span>
        <div className="manager-actions">
          <button className="ghost-button" onClick={() => void reload()}>
            <RefreshCw size={15} /> 刷新
          </button>
          <button className="ghost-button" onClick={() => void api.contentOpenFolder(instanceId, "screenshot")}>
            <FolderOpen size={15} /> 打开目录
          </button>
        </div>
      </div>

      {items === null ? (
        <div className="content-empty">正在读取…</div>
      ) : items.length === 0 ? (
        <div className="content-empty">暂无截图（游戏中按 F2 截图）</div>
      ) : (
        <div className="screenshot-grid">
          {items.map((item) => (
            <figure className="screenshot-card" key={item.name} onClick={() => void openPreview(item)}>
              <div className="screenshot-thumb">
                {thumbs[item.name] ? (
                  <img src={thumbs[item.name]} alt={item.name} loading="lazy" />
                ) : (
                  <ImageIcon size={26} />
                )}
              </div>
              <figcaption>
                <span title={item.name}>{item.name}</span>
                <span>{formatUnix(item.modified)}</span>
              </figcaption>
              <button
                className="danger-button small screenshot-delete"
                onClick={(event) => {
                  event.stopPropagation();
                  void remove(item);
                }}
                disabled={busy === item.name}
              >
                <Trash2 size={13} />
              </button>
            </figure>
          ))}
        </div>
      )}

      {preview && (
        <div className="modal-backdrop inner" onMouseDown={() => setPreview(null)}>
          <div className="preview-box">
            <div className="preview-top">
              <span>{preview.name}</span>
              <div className="preview-actions">
                <small>← → 切换 · Esc 关闭</small>
                <button className="icon-button" onClick={() => void stepPreview(-1)} title="上一张">
                  <ChevronRight size={16} className="flip" />
                </button>
                <button className="icon-button" onClick={() => void stepPreview(1)} title="下一张">
                  <ChevronRight size={16} />
                </button>
                <button className="icon-button" onClick={() => setPreview(null)}>
                  <X size={16} />
                </button>
              </div>
            </div>
            <img src={preview.url} alt={preview.name} />
          </div>
        </div>
      )}
    </div>
  );
}

function ServersPanel({
  instanceId,
  onNotice,
  onChanged,
}: {
  instanceId: string;
  onNotice: (message: string) => void;
  onChanged: () => void;
}) {
  const [entries, setEntries] = useState<ServerEntry[] | null>(null);
  const [busy, setBusy] = useState(false);

  const reload = async () => {
    try {
      setEntries(await api.serverList(instanceId));
    } catch (error) {
      setEntries([]);
      onNotice(String(error));
    }
  };

  useEffect(() => {
    void reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instanceId]);

  const update = (index: number, patch: Partial<ServerEntry>) => {
    setEntries((prev) => {
      if (!prev) return prev;
      const next = [...prev];
      next[index] = { ...next[index], ...patch };
      return next;
    });
  };

  const add = () => {
    setEntries((prev) => [...(prev ?? []), { name: "新的服务器", ip: "", hidden: false }]);
  };

  const removeAt = (index: number) => {
    setEntries((prev) => (prev ? prev.filter((_, i) => i !== index) : prev));
  };

  const save = async () => {
    if (!entries) return;
    setBusy(true);
    try {
      const payload: ServerInput[] = entries.map((entry) => ({
        name: entry.name.trim(),
        ip: entry.ip.trim(),
        hidden: entry.hidden,
        icon_base64: entry.icon_data_url ?? "",
      }));
      await api.serverSet(instanceId, payload);
      await reload();
      onChanged();
      onNotice("服务器列表已保存（原文件已备份）");
    } catch (error) {
      onNotice(String(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="content-panel manager-scroll">
      <div className="content-toolbar">
        <span className="content-hint">多人游戏服务器 · 来自 servers.dat（保存时自动备份）</span>
        <div className="manager-actions">
          <button className="ghost-button" onClick={() => void reload()}>
            <RefreshCw size={15} /> 重新读取
          </button>
          <button className="ghost-button" onClick={add}>
            <Plus size={15} /> 添加服务器
          </button>
          <button className="primary-button" onClick={() => void save()} disabled={busy || entries === null}>
            {busy ? <LoaderCircle className="spin" size={15} /> : <Check size={15} />} 保存
          </button>
        </div>
      </div>

      {entries === null ? (
        <div className="content-empty">正在读取…</div>
      ) : entries.length === 0 ? (
        <div className="content-empty">还没有保存的服务器</div>
      ) : (
        <div className="server-list">
          {entries.map((entry, index) => (
            <div className="server-row" key={index}>
              {entry.icon_data_url ? (
                <img className="server-icon" src={entry.icon_data_url} alt="" />
              ) : (
                <div className="server-icon placeholder">
                  <ServerIcon size={18} />
                </div>
              )}
              <input
                className="server-name"
                value={entry.name}
                onChange={(event) => update(index, { name: event.target.value })}
                placeholder="名称"
              />
              <input
                value={entry.ip}
                onChange={(event) => update(index, { ip: event.target.value })}
                placeholder="服务器地址，例如 mc.example.com:25565"
              />
              <label className="server-hidden" title="在服务器列表中隐藏">
                <input
                  type="checkbox"
                  checked={entry.hidden}
                  onChange={(event) => update(index, { hidden: event.target.checked })}
                />
                隐藏
              </label>
              <button className="danger-button small" onClick={() => removeAt(index)}>
                <Trash2 size={14} />
              </button>
            </div>
          ))}
        </div>
      )}
      <p className="security-note">修改仅影响本实例的 servers.dat；游戏内添加/删除的服务器需点击「重新读取」后可见。</p>
    </div>
  );
}

function ConfigPanel({ instanceId, onNotice }: { instanceId: string; onNotice: (message: string) => void }) {
  const [files, setFiles] = useState<ConfigEntry[] | null>(null);
  const [activePath, setActivePath] = useState<string>("");
  const [draft, setDraft] = useState("");
  const [dirty, setDirty] = useState(false);
  const [busy, setBusy] = useState(false);
  const [filter, setFilter] = useState("");

  const reload = async () => {
    try {
      const list = await api.configList(instanceId);
      setFiles(list);
      return list;
    } catch (error) {
      setFiles([]);
      onNotice(String(error));
      return [];
    }
  };

  useEffect(() => {
    void reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instanceId]);

  const open = async (path: string) => {
    // 切换文件前拦下未保存的改动，避免静默丢失。
    if (dirty && path !== activePath) {
      const leave = window.confirm(`「${activePath}」有未保存的改动，放弃并打开「${path}」？`);
      if (!leave) return;
    }
    try {
      const file = await api.configRead(instanceId, path);
      setActivePath(file.path);
      setDraft(file.content);
      setDirty(false);
    } catch (error) {
      onNotice(String(error));
    }
  };

  const save = async () => {
    if (!activePath) return;
    setBusy(true);
    try {
      await api.configWrite(instanceId, activePath, draft);
      await reload();
      setDirty(false);
      onNotice(`已保存 ${activePath}（原文件已备份）`);
    } catch (error) {
      onNotice(String(error));
    } finally {
      setBusy(false);
    }
  };

  const create = async () => {
    const name = window.prompt("新配置文件名（将创建在 config/ 下，例如 modid-example.toml）");
    if (!name) return;
    const cleaned = name.trim().replace(/\\/g, "/").replace(/^\/+/, "");
    if (!cleaned || cleaned.includes("..")) {
      onNotice("文件名无效");
      return;
    }
    const target = `config/${cleaned}`;
    try {
      await api.configWrite(instanceId, target, "");
      await reload();
      await open(target);
    } catch (error) {
      onNotice(String(error));
    }
  };

  const shown = (files ?? []).filter((file) => !filter || file.path.toLowerCase().includes(filter.toLowerCase()));

  return (
    <div className="config-panel">
      <div className="config-side manager-scroll">
        <div className="content-toolbar">
          <span className="content-hint">配置文件</span>
        </div>
        <div className="inline-field">
          <input value={filter} onChange={(event) => setFilter(event.target.value)} placeholder="搜索文件…" />
        </div>
        <div className="config-actions">
          <button className="ghost-button small" onClick={() => void reload()}>
            <RefreshCw size={14} /> 刷新
          </button>
          <button className="ghost-button small" onClick={() => void create()}>
            <Plus size={14} /> 新建
          </button>
        </div>
        {files === null ? (
          <div className="content-empty">正在读取…</div>
        ) : shown.length === 0 ? (
          <div className="content-empty">没有可编辑的配置文件</div>
        ) : (
          <div className="config-file-list">
            {shown.map((file) => (
              <button
                key={file.path}
                className={`config-file ${activePath === file.path ? "active" : ""}`}
                title={`${file.path} · ${formatSize(file.size)}`}
                onClick={() => void open(file.path)}
              >
                <FileText size={13} />
                <span>{file.path}</span>
              </button>
            ))}
          </div>
        )}
      </div>
      <div className="config-editor">
        {activePath ? (
          <>
            <div className="content-toolbar">
              <span className="content-hint" title={activePath}>
                {activePath}
                {dirty ? " · 未保存" : ""}
              </span>
              <div className="manager-actions">
                <button className="primary-button" onClick={() => void save()} disabled={busy || !dirty}>
                  {busy ? <LoaderCircle className="spin" size={15} /> : <Check size={15} />} 保存
                </button>
              </div>
            </div>
            <textarea
              className="config-textarea"
              value={draft}
              spellCheck={false}
              onChange={(event) => {
                setDraft(event.target.value);
                setDirty(true);
              }}
              onKeyDown={(event) => {
                if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
                  event.preventDefault();
                  if (dirty && !busy) void save();
                }
              }}
            />
            <p className="security-note">保存时自动在同目录生成 .aurora-bak 备份；仅支持文本文件（≤1 MB）。</p>
          </>
        ) : (
          <div className="content-empty">从左侧选择一个配置文件进行编辑（options.txt 与 config/ 目录）</div>
        )}
      </div>
    </div>
  );
}

async function withBusy(
  setBusy: (value: string | null) => void,
  key: string,
  action: () => Promise<void>,
): Promise<void> {
  setBusy(key);
  try {
    await action();
  } catch (error) {
    console.error(error);
    throw error;
  } finally {
    setBusy(null);
  }
}

function LogPanel({ instanceId, onClose }: { instanceId: string; onClose: () => void }) {
  const [lines, setLines] = useState<string[]>([]);
  const [status, setStatus] = useState("idle");
  const endRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    void api.instanceLog(instanceId).then(setLines).catch(() => undefined);
    void api.launchStatus(instanceId).then(setStatus).catch(() => undefined);
    const unlistenLog = listen<{ instance_id: string; line: string }>("game-log", (event) => {
      if (event.payload.instance_id !== instanceId) return;
      const line = event.payload.line;
      if (line.startsWith("[Aurora] 开始准备启动文件") || line.startsWith("[Aurora] 检测到游戏启动崩溃")) {
        setStatus("preparing");
      } else if (line.startsWith("[Aurora] 启动 Java 进程")) {
        setStatus("running");
      }
      setLines((current) => [...current, line].slice(-1000));
    });
    const unlistenExit = listen<{
      instance_id: string;
      code?: number | null;
      startup_crash?: boolean;
    }>("game-exit", (event) => {
      if (event.payload.instance_id !== instanceId) return;
      setStatus("exited");
      const crashTag = event.payload.startup_crash ? "（启动崩溃）" : "";
      setLines((current) => [
        ...current,
        `[Aurora] 进程退出，代码 ${event.payload.code ?? "-"}${crashTag}`,
      ]);
    });
    return () => {
      void unlistenLog.then((fn) => fn());
      void unlistenExit.then((fn) => fn());
    };
  }, [instanceId]);

  useEffect(() => {
    endRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [lines]);

  return (
    <section className="log-panel">
      <header className="log-head">
        <div>
          <span className="eyebrow">GAME LOG · {status}</span>
          <strong>游戏控制台</strong>
        </div>
        <div className="log-actions">
          <button
            className="ghost-button"
            onClick={() => {
              void api.instanceLog(instanceId).then(setLines).catch(() => undefined);
            }}
          >
            <RefreshCw size={15} /> 刷新
          </button>
          <button
            className="ghost-button"
            onClick={() => {
              void api.killInstance(instanceId).catch(() => undefined);
            }}
          >
            停止
          </button>
          <button className="icon-button" onClick={onClose}>
            <X size={16} />
          </button>
        </div>
      </header>
      <div className="log-lines">
        {lines.length === 0 && <p className="security-note">暂无日志，启动游戏后会在这里显示。</p>}
        {lines.map((line, index) => (
          <div className="log-line" key={`${index}-${line.slice(0, 12)}`}>{line}</div>
        ))}
        <div ref={endRef} />
      </div>
    </section>
  );
}

function Loaders({
  focus,
  setFocus,
  instances,
  activeId,
  manifest,
  onNotice,
  onOpenExternal,
  onCreate,
  onRefresh,
}: {
  focus: LoaderId;
  setFocus: (id: LoaderId) => void;
  instances: Instance[];
  activeId: string;
  manifest: VersionManifest | null;
  onNotice: (message: string) => void;
  onOpenExternal: (url: string) => void;
  onCreate: () => void;
  onRefresh: () => Promise<void>;
}) {
  const active = instances.find((item) => item.id === activeId);
  const [gameVersion, setGameVersion] = useState("");
  const [catalog, setCatalog] = useState<LoaderCatalog | null>(null);
  const [loading, setLoading] = useState(false);
  const [downloading, setDownloading] = useState<string | null>(null);
  const [installing, setInstalling] = useState<string | null>(null);
  const [targetId, setTargetId] = useState(activeId || instances[0]?.id || "");
  const effectiveVersion = gameVersion || active?.minecraft_version || manifest?.latest_release || "1.21.1";
  const target = instances.find((item) => item.id === targetId) ?? instances[0];
  const versions = useMemo(
    () => (manifest?.versions ?? []).filter((item) => item.kind === "release").slice(0, 120),
    [manifest],
  );

  useEffect(() => {
    let cancelled = false;
    setCatalog(null);
    if (focus === "vanilla") return;
    setLoading(true);
    api
      .loaderVersions(focus, effectiveVersion)
      .then((value) => {
        if (!cancelled) setCatalog(value);
      })
      .catch((error) => {
        if (!cancelled) onNotice(String(error));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [focus, effectiveVersion, onNotice]);

  useEffect(() => {
    if (!targetId && instances[0]) setTargetId(instances[0].id);
  }, [instances, targetId]);

  const installerUrl = (version: string): string | null => {
    if (!catalog) return null;
    if (catalog.installer_url) return catalog.installer_url;
    if (catalog.installer_template) {
      return catalog.installer_template
        .replaceAll("{mc}", catalog.game_version)
        .replaceAll("{version}", version);
    }
    return null;
  };

  const downloadInstaller = async (version: string) => {
    if (!target) {
      onNotice("请先创建一个实例作为下载目标");
      return;
    }
    const url = installerUrl(version);
    if (!url) {
      onNotice("该加载器没有可自动下载的安装器，请打开官方页面");
      return;
    }
    setDownloading(version);
    try {
      const path = await api.downloadLoaderInstaller(target.id, url);
      onNotice(`安装器已下载到 ${path}`);
    } catch (error) {
      onNotice(String(error));
    } finally {
      setDownloading(null);
    }
  };

  const autoLoader = ["fabric", "legacyfabric", "forge", "neoforge", "cleanroom"].includes(focus);

  const loadersProgress = useLoaderProgress(installing !== null);
  const installVersion = async (version: string) => {
    if (!target) {
      onNotice("请先创建一个实例作为安装目标");
      return;
    }
    setInstalling(version);
    try {
      const result = await api.installLoader(target.id, focus, version);
      await onRefresh();
      onNotice(
        focus === "vanilla"
          ? `原版 ${result.version_id} 已装到实例（版本 JSON + 本体 + 库）`
          : `加载器安装完成：${result.version_id}`
      );
    } catch (error) {
      onNotice(String(error));
    } finally {
      setInstalling(null);
    }
  };

  const entry = loaderEntries.find((item) => item.id === focus);

  return (
    <div className="page-stack">
      <section className="section-heading">
        <div>
          <span className="eyebrow">LOADER INSTALLERS</span>
          <h3>{entry?.label ?? focus}</h3>
          <p className="section-subtitle">官方版本列表与安装器下载；首版不自动执行安装器。</p>
        </div>
        <button className="ghost-button" onClick={onCreate}>
          <Plus size={16} /> 新建实例
        </button>
      </section>

      <div className="loader-tabs">
        {loaderEntries.map((item) => (
          <button
            key={item.id}
            className={focus === item.id ? "selected" : ""}
            onClick={() => setFocus(item.id)}
          >
            <item.icon size={16} /> {item.label}
          </button>
        ))}
      </div>

      {focus === "vanilla" ? (
        <section className="loader-panel">
          <div className="loader-panel-head">
            <label className="filter-field">
              Minecraft 版本
              <select value={effectiveVersion} onChange={(event) => setGameVersion(event.target.value)}>
                {versions.length === 0 && <option value={effectiveVersion}>{effectiveVersion}</option>}
                {versions.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.id}
                  </option>
                ))}
              </select>
            </label>
            <label className="filter-field">
              下载到实例
              <select value={target?.id ?? ""} onChange={(event) => setTargetId(event.target.value)}>
                <option value="">请选择实例</option>
                {instances.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.name} · {item.minecraft_version}
                  </option>
                ))}
              </select>
            </label>
            <button className="ghost-button" onClick={onCreate}>
              <Plus size={15} /> 创建原版实例
            </button>
          </div>
          <div className="inline-note">
            按 Mojang 官方清单下版本 JSON、本体 jar 与启动计划要读的那批库。原生包只有 glibc 版
            <code>.so</code>，bionic 加载不了，所以装完仍进不了游戏——这一步是为了把「卡在哪」变成能读的话。
          </div>
          <div className="loader-version-row">
            <div>
              <strong>{effectiveVersion}</strong>
              <small>{target ? `${target.name} · ${target.minecraft_version}` : "未选择实例"}</small>
            </div>
            <div className="loader-version-actions">
              <button
                className="primary-button"
                disabled={installing !== null || !target}
                onClick={() => void installVersion(effectiveVersion)}
              >
                {installing !== null ? (
                  <LoaderCircle className="spin" size={15} />
                ) : (
                  <Download size={15} />
                )}
                下载原版到实例
              </button>
              {installing !== null && loadersProgress && (
                <LoaderProgressLine progress={loadersProgress} />
              )}
            </div>
          </div>
        </section>
      ) : (
        <section className="loader-panel">
          <div className="loader-panel-head">
            <label className="filter-field">
              Minecraft 版本
              <select value={effectiveVersion} onChange={(event) => setGameVersion(event.target.value)}>
                {versions.length === 0 && <option value={effectiveVersion}>{effectiveVersion}</option>}
                {versions.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.id}
                  </option>
                ))}
              </select>
            </label>
            <label className="filter-field">
              下载到实例
              <select value={target?.id ?? ""} onChange={(event) => setTargetId(event.target.value)}>
                <option value="">请选择实例</option>
                {instances.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.name} · {item.minecraft_version}
                  </option>
                ))}
              </select>
            </label>
            <button className="ghost-button" onClick={() => onOpenExternal(catalog?.page ?? "https://minecraft.net/")}>
              <ExternalLink size={15} /> 官方页面
            </button>
          </div>

          {catalog?.note && <div className="inline-note">{catalog.note}</div>}
          {loading && (
            <div className="file-loading">
              <LoaderCircle className="spin" size={18} /> 正在获取版本列表
            </div>
          )}
          {!loading && catalog && catalog.versions.length === 0 && (
            <div className="inline-note">该加载器没有可自动获取的版本，请从官方页面下载后手动导入。</div>
          )}
          <div className="loader-version-list">
            {(catalog?.versions ?? []).map((version) => (
              <div className="loader-version-row" key={version}>
                <div>
                  <strong>{version}</strong>
                  <small>{catalog?.name} · {effectiveVersion}</small>
                </div>
                <div className="loader-version-actions">
                  <button
                    className="ghost-button"
                    disabled={downloading === version || !installerUrl(version)}
                    onClick={() => void downloadInstaller(version)}
                  >
                    {downloading === version ? <LoaderCircle className="spin" size={15} /> : <Download size={15} />}
                    下载安装器
                  </button>
                  {autoLoader && (
                    <button
                      className="primary-button"
                      disabled={installing === version || !target}
                      onClick={() => void installVersion(version)}
                    >
                      {installing === version ? <LoaderCircle className="spin" size={15} /> : <Play size={15} />}
                      安装到实例
                    </button>
                  )}
                  {installing === version && loadersProgress && (
                    <LoaderProgressLine progress={loadersProgress} />
                  )}
                </div>
              </div>
            ))}
          </div>
          {catalog?.installer_url && (
            <p className="security-note">安装器地址：{catalog.installer_url}</p>
          )}
        </section>
      )}
    </div>
  );
}

function AiCard({
  settings,
  onNotice,
}: {
  settings: AppSettings;
  onNotice: (message: string) => void;
}) {
  const [view, setView] = useState<AiSettingsView | null>(null);
  const [enabled, setEnabled] = useState(true);
  const [baseUrl, setBaseUrl] = useState("");
  const [model, setModel] = useState("");
  const [name, setName] = useState("小七");
  const [key, setKey] = useState("");
  const [testMessage, setTestMessage] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [reply, setReply] = useState("");

  useEffect(() => {
    api
      .aiSettings()
      .then((loaded) => {
        setView(loaded);
        setEnabled(loaded.enabled);
        setBaseUrl(loaded.base_url);
        setModel(loaded.model);
        setName(loaded.name);
      })
      .catch((error) => onNotice(String(error)));
  }, [settings]);

  const save = async () => {
    setBusy("save");
    try {
      const saved = await api.aiSaveSettings({
        enabled,
        base_url: baseUrl.trim(),
        model: model.trim(),
        key: key.trim() || undefined,
        name: name.trim(),
      });
      setView(saved);
      setKey("");
      onNotice("AI 伙伴设置已保存（密钥 DPAPI 加密，不写日志）");
    } catch (error) {
      onNotice(String(error));
    } finally {
      setBusy(null);
    }
  };

  const test = async () => {
    setBusy("test");
    setReply("");
    try {
      const result = await api.aiTestChat(testMessage.trim() || "你好，做个自我介绍吧");
      setReply(result.reply);
    } catch (error) {
      setReply(`测试失败：${String(error)}`);
    } finally {
      setBusy(null);
    }
  };

  return (
    <section className="settings-card">
      <div className="settings-heading">
        <div className="setting-icon ai">
          <Sparkles size={22} />
        </div>
        <div>
          <h3>AI 伙伴（游戏内）</h3>
          <p>
            安装 Companion 模组后，伙伴（银铃 · GLM 狐娘模型）会随玩家进入世界、观察操作、陪你聊天；
            在游戏里用 #ai 还能让她帮忙收集材料、打怪、合成，或说「你自己去玩」让她自主游玩。
          </p>
        </div>
      </div>
      <div className="toggle-row">
        <label className="toggle">
          <input
            type="checkbox"
            checked={enabled}
            onChange={(event) => setEnabled(event.target.checked)}
          />
          <span>启用 AI 伙伴（启动游戏时自动注入）</span>
        </label>
      </div>
      <label className="field-label">
        伙伴名字
        <input
          value={name}
          onChange={(event) => setName(event.target.value)}
          placeholder="小七"
          spellCheck={false}
        />
      </label>
      <div className="field-label">
        服务商预设（一键填入接口地址与模型）
        <div className="inline-field">
          <button
            type="button"
            className="ghost-button"
            onClick={() => {
              setBaseUrl("https://open.bigmodel.cn/api/paas/v4");
              setModel("glm-5.4");
            }}
          >
            智谱 GLM · 狐娘
          </button>
          <button
            type="button"
            className="ghost-button"
            onClick={() => {
              setBaseUrl("https://api.deepseek.com");
              setModel("deepseek-chat");
            }}
          >
            DeepSeek
          </button>
        </div>
      </div>
      <label className="field-label">
        接口地址（OpenAI 兼容；DeepSeek 填 https://api.deepseek.com，智谱填 https://open.bigmodel.cn/api/paas/v4）
        <input
          value={baseUrl}
          onChange={(event) => setBaseUrl(event.target.value)}
          placeholder="https://open.bigmodel.cn/api/paas/v4"
          spellCheck={false}
        />
      </label>
      <label className="field-label">
        模型
        <input
          value={model}
          onChange={(event) => setModel(event.target.value)}
          placeholder="glm-5.4 / deepseek-chat"
          spellCheck={false}
        />
      </label>
      <label className="field-label">
        API Key {view?.key_set && <span className="pill mini">已加密保存</span>}
        <input
          type="password"
          value={key}
          onChange={(event) => setKey(event.target.value)}
          placeholder={view?.key_set ? "已保存，留空保持不变" : "sk-..."}
          autoComplete="new-password"
        />
      </label>
      <div className="settings-actions">
        <button className="primary-button" onClick={() => void save()} disabled={busy !== null}>
          {busy === "save" ? <LoaderCircle className="spin" size={15} /> : <Check size={15} />} 保存
        </button>
      </div>
      <label className="field-label">
        对话测试
        <div className="inline-field">
          <input
            value={testMessage}
            onChange={(event) => setTestMessage(event.target.value)}
            placeholder="给我一点挖矿建议"
          />
          <button className="ghost-button" onClick={() => void test()} disabled={busy !== null}>
            {busy === "test" ? <LoaderCircle className="spin" size={15} /> : <Sparkles size={15} />} 发送
          </button>
        </div>
      </label>
      {reply && <p className="security-note">小七：{reply}</p>}
      <p className="security-note">
        Key 经 DPAPI 加密存放，只在启动器本地使用（模组 → 本地回环 → 启动器 → AI 接口），不写入日志，也不进模组配置。
        游戏内用 <b>#ai 你的问题</b> 与伙伴对话；单机模式还会出现跟随的银铃（狐娘）实体。
        点「智谱 GLM · 狐娘」一键填入智谱接口地址与模型（glm-5.4），再填入智谱 API Key 即可使用智谱接口。
        动作指令示例：<b>#ai 帮我砍树收集木头</b>、<b>#ai 去打怪</b>、<b>#ai 做一把石镐</b>、<b>#ai 你自己去玩</b>；
        动作都由你的客户端角色执行（正常键鼠输入与客户端数据包），不会绕过服务器规则。
      </p>
    </section>
  );
}

function SettingsPage({
  info,
  settings,
  sakura,
  onSave,
  onRefreshSakura,
  onRefreshInfo,
  onNotice,
}: {
  info: AppInfo | null;
  settings: AppSettings;
  sakura: string;
  onSave: (next: AppSettings) => Promise<void>;
  onRefreshSakura: () => Promise<void>;
  onRefreshInfo: () => Promise<void>;
  onNotice: (message: string) => void;
}) {
  const [key, setKey] = useState("");
  const [proxy, setProxy] = useState(settings.proxy);
  const [sakuraEnabled, setSakuraEnabled] = useState(settings.sakura_enabled);
  const [sharedGameDir, setSharedGameDir] = useState(settings.shared_game_dir);
  const [downloadSource, setDownloadSource] = useState(settings.download_source || "official");
  const [mpPeers, setMpPeers] = useState(settings.mp_peers || "");
  const [msClientId, setMsClientId] = useState(settings.ms_client_id);
  const [instancesDir, setInstancesDir] = useState(settings.instances_dir || "");
  const [dataDir, setDataDir] = useState(settings.data_dir || "");
  const [sakuraSource, setSakuraSource] = useState(settings.sakura_source || "");
  const [launchPipeline, setLaunchPipeline] = useState(settings.launch_pipeline || "native");
  const [jvmOptimize, setJvmOptimize] = useState(settings.jvm_optimize !== false);
  const [jvmGc, setJvmGc] = useState(settings.jvm_gc || "g1");
  const [extraJvmArgs, setExtraJvmArgs] = useState(settings.extra_jvm_args || "");
  const [extraGameArgs, setExtraGameArgs] = useState(settings.extra_game_args || "");
  const [windowWidth, setWindowWidth] = useState(String(settings.window_width || 854));
  const [windowHeight, setWindowHeight] = useState(String(settings.window_height || 480));
  const [windowFullscreen, setWindowFullscreen] = useState(settings.window_fullscreen || false);
  const [worldBackup, setWorldBackup] = useState(settings.world_backup_enabled !== false);
  const [worldKeep, setWorldKeep] = useState(String(settings.world_backup_keep ?? 8));
  const [worldMaxMb, setWorldMaxMb] = useState(String(settings.world_backup_max_mb ?? 1024));
  const [worldAutoRollback, setWorldAutoRollback] = useState(settings.world_rollback_auto !== false);
  const [runtimeMode, setRuntimeMode] = useState(settings.runtime_mode || "auto");
  const [runtimeOverview, setRuntimeOverview] = useState<RuntimeOverview | null>(null);
  const [runtimeBusy, setRuntimeBusy] = useState("");
  const [runtimeLine, setRuntimeLine] = useState("");
  const [accounts, setAccounts] = useState<AccountView[]>([]);
  const [offlineName, setOfflineName] = useState("");
  const [deviceCode, setDeviceCode] = useState<DeviceCode | null>(null);
  const [pollMessage, setPollMessage] = useState("");
  const [pollHint, setPollHint] = useState<string | null>(null);
  const [checkingClient, setCheckingClient] = useState(false);
  const [clientCheck, setClientCheck] = useState("");
  const [lsUsername, setLsUsername] = useState("");
  const [lsPassword, setLsPassword] = useState("");
  const [lsProfiles, setLsProfiles] = useState<YggdrasilProfile[]>([]);
  const [lsPendingId, setLsPendingId] = useState<string | null>(null);
  const [lsSelected, setLsSelected] = useState("");
  const [lsBusy, setLsBusy] = useState(false);
  const [lsOauth, setLsOauth] = useState<LittleSkinOauthDevice | null>(null);
  const [lsOauthMessage, setLsOauthMessage] = useState("");
  const [lsOauthBusy, setLsOauthBusy] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState("");
  const [updateCheck, setUpdateCheck] = useState<UpdateCheck | null>(null);
  const [updateBusy, setUpdateBusy] = useState(false);
  const [updateProgress, setUpdateProgress] = useState<UpdateProgress | null>(null);
  const [updateResult, setUpdateResult] = useState("");
  const [updateDone, setUpdateDone] = useState("");
  const [cacheClearing, setCacheClearing] = useState(false);
  const [cacheResult, setCacheResult] = useState("");

  const clearCache = async () => {
    if (
      !window.confirm(
        "清除游戏缓存：删除共享目录与所有实例下的 assets。libraries 一律保留（含原版库与 Forge/OptiFine 等安装器生成的文件，删除后需重新下载甚至无法恢复）。存档、模组、配置、日志不受影响。继续？",
      )
    ) {
      return;
    }
    setCacheClearing(true);
    setCacheResult("");
    try {
      const report = await api.clearGameCache();
      setCacheResult(
        report.cleared === 0
          ? "没有找到可清理的缓存目录。"
          : `已清理 ${report.cleared} 个缓存目录，释放 ${formatSize(report.freed_bytes)}${
              report.failed.length ? `；${report.failed.length} 个目录清理失败（可能被占用）：${report.failed.join("；")}` : ""
            }`,
      );
    } catch (error) {
      setCacheResult(String(error));
    } finally {
      setCacheClearing(false);
    }
  };

  const runUpdateCheck = async () => {
    setUpdateBusy(true);
    setUpdateResult("");
    setUpdateDone("");
    try {
      const result = await api.checkForUpdate();
      setUpdateCheck(result);
      setUpdateResult(
        result.update_available
          ? `发现新版本 v${result.latest}（当前 v${result.current}）`
          : `已是最新版本 v${result.current}`,
      );
    } catch (error) {
      setUpdateResult(String(error));
    } finally {
      setUpdateBusy(false);
    }
  };

  const updateAssetLabel = (kind: string) => {
    switch (kind) {
      case "setup":
        return "安装版";
      case "portable":
        return "便携版";
      case "appimage":
        return "AppImage";
      case "deb":
        return "DEB 安装包";
      case "rpm":
        return "RPM 安装包";
      case "dmg":
        return "macOS 安装包";
      case "archive":
        return "压缩包";
      default:
        return "更新包";
    }
  };

  const downloadUpdateAsset = async (asset: UpdateAsset) => {
    setUpdateBusy(true);
    setUpdateProgress({ filename: asset.name, downloaded: 0, total: asset.size });
    setUpdateDone("");
    try {
      const result = await api.downloadUpdate(asset);
      if (asset.kind === "setup") {
        setUpdateDone(
          "已下载并校验通过：正在自动完成更新——安装器就地覆盖旧版本，实例、账户与设置数据保留，随后自动重启启动器…",
        );
        await api.applyUpdate(result.path);
      } else if (asset.kind === "deb" || asset.kind === "rpm") {
        setUpdateDone(
          "已下载并校验通过：即将弹出系统授权安装新版本，安装完成后自动重启启动器——实例、账户与设置数据保留…",
        );
        await api.applyUpdate(result.path);
      } else if (asset.kind === "portable") {
        setUpdateDone(
          "已下载并校验通过：正在用新版便携包替换当前程序并自动重启——旧版本文件会自动清除，实例、账户与设置数据保留…",
        );
        await api.applyPortableUpdate(result.path);
      } else if (asset.kind === "appimage") {
        setUpdateDone(
          "已下载并校验通过：正在用新版 AppImage 替换当前程序并自动重启——旧版本文件会自动清除，实例、账户与设置数据保留…",
        );
        await api.applyPortableUpdate(result.path);
      } else {
        setUpdateDone(
          "已下载并校验通过：该更新包不支持自动安装，请从更新目录手动安装（可点「打开更新目录」）。",
        );
      }
    } catch (error) {
      setUpdateDone("");
      setUpdateResult(String(error));
    } finally {
      setUpdateBusy(false);
      setUpdateProgress(null);
    }
  };

  useEffect(() => {
    const unlisten = listen<UpdateProgress>("update-progress", (event) => {
      setUpdateProgress(event.payload);
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, []);

  const loadAccounts = async () => {
    try {
      setAccounts(await api.accounts());
    } catch (error) {
      onNotice(String(error));
    }
  };

  useEffect(() => {
    setProxy(settings.proxy);
    setSakuraEnabled(settings.sakura_enabled);
    setSharedGameDir(settings.shared_game_dir);
    setDownloadSource(settings.download_source || "official");
    setMpPeers(settings.mp_peers || "");
    setInstancesDir(settings.instances_dir || "");
    setDataDir(settings.data_dir || "");
    setSakuraSource(settings.sakura_source || "");
    setLaunchPipeline(settings.launch_pipeline || "native");
    setJvmOptimize(settings.jvm_optimize !== false);
    setJvmGc(settings.jvm_gc || "g1");
    setExtraJvmArgs(settings.extra_jvm_args || "");
    setExtraGameArgs(settings.extra_game_args || "");
    setWindowWidth(String(settings.window_width || 854));
    setWindowHeight(String(settings.window_height || 480));
    setWindowFullscreen(settings.window_fullscreen || false);
    setMsClientId(settings.ms_client_id);
    setRuntimeMode(settings.runtime_mode || "auto");
  }, [settings]);

  useEffect(() => {
    void api
      .runtimeStatus()
      .then(setRuntimeOverview)
      .catch(() => setRuntimeOverview(null));
  }, []);

  useEffect(() => {
    const unlisten = listen<RuntimeProgressEvent>("runtime-progress", (event) => {
      setRuntimeLine(event.payload.line);
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, []);

  const loadRuntimeOverview = async () => {
    try {
      setRuntimeOverview(await api.runtimeStatus());
    } catch (error) {
      onNotice(String(error));
    }
  };

  const installRuntime = async (component: string) => {
    setRuntimeBusy(component);
    setRuntimeLine("正在准备内置运行时…");
    try {
      const info = await api.runtimeInstall(component);
      onNotice(`内置运行时（Java ${info.major}）已就绪，共 ${info.files} 个文件`);
      await loadRuntimeOverview();
    } catch (error) {
      onNotice(String(error));
    } finally {
      setRuntimeBusy("");
      setRuntimeLine("");
    }
  };

  const removeRuntime = async (component: string) => {
    if (!window.confirm("确定删除该内置运行时？删除后启动器会回退到系统 Java（没有可用 Java 时将无法启动）。")) {
      return;
    }
    setRuntimeBusy(component);
    try {
      const freed = await api.runtimeRemove(component);
      onNotice(`已释放 ${formatSize(freed)} 内置运行时空间`);
      await loadRuntimeOverview();
    } catch (error) {
      onNotice(String(error));
    } finally {
      setRuntimeBusy("");
    }
  };

  useEffect(() => {
    void loadAccounts();
  }, []);

  const saveKey = async () => {
    setBusy("key");
    try {
      await api.setCurseForgeKey(key);
      setKey("");
      await onRefreshInfo();
      onNotice("CurseForge API Key 已加密保存");
    } catch (error) {
      onNotice(String(error));
    } finally {
      setBusy(null);
    }
  };

  const clearKey = async () => {
    try {
      await api.clearCurseForgeKey();
      await onRefreshInfo();
      onNotice("CurseForge API Key 已移除");
    } catch (error) {
      onNotice(String(error));
    }
  };

  const test = async () => {
    setTesting(true);
    setTestResult("");
    try {
      const result = await api.testProxy(proxy.trim());
      setTestResult(`${result.ok ? "可用" : "失败"} · HTTP ${result.status || "-"} · ${result.latency_ms} ms · ${result.message}`);
    } catch (error) {
      setTestResult(String(error));
    } finally {
      setTesting(false);
    }
  };

  const saveProxy = async () => {
    await onSave({ ...settings, proxy: proxy.trim() });
    onNotice("网络设置已保存");
  };

  const saveDownload = async () => {
    await onSave({
      ...settings,
      download_source: downloadSource,
      shared_game_dir: sharedGameDir.trim(),
      mp_peers: mpPeers.trim(),
      instances_dir: instancesDir.trim(),
      data_dir: dataDir.trim(),
      sakura_source: sakuraSource.trim(),
    });
    onNotice(
      dataDir.trim() && dataDir.trim() !== (settings.data_dir || "")
        ? "数据目录已更新，现有数据（账户/实例索引/缓存）已复制到新位置；引导配置仍保留在默认目录"
        : "下载与目录设置已保存",
    );
  };

  const chooseSharedDir = async () => {
    const path = await api.pickFolder();
    if (path) setSharedGameDir(path);
  };

  const saveLaunch = async () => {
    await onSave({
      ...settings,
      launch_pipeline: launchPipeline,
      jvm_optimize: jvmOptimize,
      jvm_gc: jvmGc,
      extra_jvm_args: extraJvmArgs.trim(),
      extra_game_args: extraGameArgs.trim(),
      window_width: Math.min(7680, Math.max(100, Number(windowWidth) || 854)),
      window_height: Math.min(4320, Math.max(100, Number(windowHeight) || 480)),
      window_fullscreen: windowFullscreen,
      world_backup_enabled: worldBackup,
      world_backup_keep: Math.min(50, Math.max(1, Number(worldKeep) || 8)),
      world_backup_max_mb: Math.min(262_144, Math.max(16, Number(worldMaxMb) || 1024)),
      world_rollback_auto: worldAutoRollback,
      runtime_mode: runtimeMode,
    });
    onNotice("启动与性能设置已保存");
    void api
      .runtimeStatus()
      .then(setRuntimeOverview)
      .catch(() => setRuntimeOverview(null));
  };

  const saveMsClient = async () => {
    await onSave({ ...settings, ms_client_id: msClientId.trim() });
    onNotice("微软 Client ID 已保存");
  };

  const checkMsClient = async () => {
    setCheckingClient(true);
    setClientCheck("");
    try {
      const result = await api.msCheckClientId(msClientId);
      setClientCheck(result.message);
    } catch (error) {
      setClientCheck(String(error));
    } finally {
      setCheckingClient(false);
    }
  };

  const openReview = async () => {
    await api
      .openExternal("https://aka.ms/AppRegInfo")
      .catch((error) => onNotice(String(error)));
  };

  const openAzureApps = async () => {
    await api
      .openExternal("https://portal.azure.com/#blade/Microsoft_AAD_RegisteredApps/ApplicationsListBlade")
      .catch((error) => onNotice(String(error)));
  };

  const loginLittleskin = async () => {
    if (!lsUsername.trim() || !lsPassword) {
      onNotice("请填写 LittleSkin 邮箱/用户名和密码");
      return;
    }
    setLsBusy(true);
    try {
      const result = await api.yggdrasilLogin("", lsUsername.trim(), lsPassword);
      if (result.account) {
        setLsPassword("");
        setLsProfiles([]);
        setLsPendingId(null);
        await loadAccounts();
        onNotice(`LittleSkin 登录成功：${result.account.name}`);
      } else if (result.pending_id) {
        setLsProfiles(result.profiles);
        setLsPendingId(result.pending_id);
        setLsSelected(result.profiles[0]?.id ?? "");
      } else {
        onNotice("LittleSkin 登录失败：服务器没有返回角色");
      }
    } catch (error) {
      onNotice(String(error));
    } finally {
      setLsBusy(false);
    }
  };

  const finishLittleskin = async () => {
    if (!lsPendingId || !lsSelected) return;
    setLsBusy(true);
    try {
      const account = await api.yggdrasilSelect(lsPendingId, lsSelected);
      setLsPassword("");
      setLsProfiles([]);
      setLsPendingId(null);
      await loadAccounts();
      onNotice(`LittleSkin 登录成功：${account.name}`);
    } catch (error) {
      onNotice(String(error));
    } finally {
      setLsBusy(false);
    }
  };

  const startLsOauth = async () => {
    setLsOauthBusy(true);
    setLsOauthMessage("");
    try {
      const device = await api.littleskinOauthStart();
      setLsOauth(device);
      void api
        .openExternal(device.verification_uri_complete || device.verification_uri)
        .catch(() => undefined);
      void navigator.clipboard?.writeText(device.user_code).catch(() => undefined);
    } catch (error) {
      onNotice(String(error));
    } finally {
      setLsOauthBusy(false);
    }
  };

  const copyLsOauthCode = () => {
    if (!lsOauth) return;
    void navigator.clipboard
      ?.writeText(lsOauth.user_code)
      .then(() => onNotice("授权码已复制"))
      .catch(() => onNotice("复制失败，请手动选择授权码"));
  };

  const openLsOauth = () => {
    if (!lsOauth) return;
    void api
      .openExternal(lsOauth.verification_uri_complete || lsOauth.verification_uri)
      .catch((error) => onNotice(String(error)));
  };

  const openLsOauthManage = () => {
    void api
      .openExternal("https://littleskin.cn/user/oauth/manage")
      .catch((error) => onNotice(String(error)));
  };

  useEffect(() => {
    if (!lsOauth) return;
    let cancelled = false;
    let delay = Math.max(3, lsOauth.interval) * 1000;
    let elapsed = 0;
    let timer = 0;
    const tick = async () => {
      if (cancelled) return;
      try {
        const result = await api.littleskinOauthPoll(lsOauth.device_code);
        if (cancelled) return;
        setLsOauthMessage(result.message);
        if (result.status === "success") {
          setLsOauth(null);
          setLsPassword("");
          await loadAccounts();
          onNotice("LittleSkin 授权登录成功");
          return;
        }
        if (result.status === "slow_down") {
          delay += 5000;
        }
        if (result.terminal) {
          return;
        }
      } catch (error) {
        if (!cancelled) setLsOauthMessage(String(error));
      }
      elapsed += delay;
      if (elapsed > lsOauth.expires_in * 1000) {
        setLsOauthMessage("授权码已过期，请重新发起授权登录");
        return;
      }
      timer = window.setTimeout(() => void tick(), delay);
    };
    timer = window.setTimeout(() => void tick(), delay);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [lsOauth?.device_code]);

  const toggleSakura = async (enabled: boolean) => {
    setSakuraEnabled(enabled);
    await onSave({ ...settings, sakura_enabled: enabled });
    if (enabled) {
      await onRefreshSakura();
    }
  };

  const addOffline = async () => {
    setBusy("offline");
    try {
      await api.addOfflineAccount(offlineName.trim());
      setOfflineName("");
      await loadAccounts();
      onNotice("离线账户已添加并设为当前账户");
    } catch (error) {
      onNotice(String(error));
    } finally {
      setBusy(null);
    }
  };

  const startMsLogin = async () => {
    setBusy("ms");
    setPollMessage("");
    setPollHint(null);
    try {
      const code = await api.msStartLogin();
      setDeviceCode(code);
      void api
        .openExternal(code.verification_uri_complete || code.verification_uri)
        .catch(() => undefined);
      void navigator.clipboard?.writeText(code.user_code).catch(() => undefined);
    } catch (error) {
      onNotice(String(error));
    } finally {
      setBusy(null);
    }
  };

  const pollMsLogin = async () => {
    if (!deviceCode) return;
    setBusy("poll");
    try {
      const result = await api.msPollLogin(deviceCode.device_code);
      setPollMessage(result.message);
      setPollHint(result.hint ?? null);
      if (result.status === "success") {
        setDeviceCode(null);
        setPollHint(null);
        await loadAccounts();
        onNotice("微软账户登录成功");
      }
    } catch (error) {
      onNotice(String(error));
    } finally {
      setBusy(null);
    }
  };

  useEffect(() => {
    if (!deviceCode) return;
    let cancelled = false;
    let delay = Math.max(5, deviceCode.interval) * 1000;
    let elapsed = 0;
    let timer = 0;
    const tick = async () => {
      if (cancelled) return;
      try {
        const result = await api.msPollLogin(deviceCode.device_code);
        if (cancelled) return;
        setPollMessage(result.message);
        setPollHint(result.hint ?? null);
        if (result.status === "success") {
          setDeviceCode(null);
          setPollHint(null);
          await loadAccounts();
          onNotice("微软账户登录成功");
          return;
        }
        if (result.status === "slow_down") {
          delay += 5000;
        }
        if (result.terminal) {
          return;
        }
      } catch (error) {
        if (!cancelled) setPollMessage(String(error));
      }
      elapsed += delay;
      if (elapsed > deviceCode.expires_in * 1000) {
        setPollMessage("设备码已过期，请重新点击微软登录");
        return;
      }
      timer = window.setTimeout(() => void tick(), delay);
    };
    timer = window.setTimeout(() => void tick(), delay);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [deviceCode?.device_code]);

  const sysOpen = async () => {
    if (!deviceCode) return;
    await api
      .openExternal(deviceCode.verification_uri_complete || deviceCode.verification_uri)
      .catch((error) => onNotice(String(error)));
  };

  return (
    <div className="page-stack settings-page">
      <section className="settings-card">
        <div className="settings-heading">
          <div className="setting-icon">
            <ShieldCheck size={22} />
          </div>
          <div>
            <h3>CurseForge API</h3>
            <p>密钥只在 Rust 侧使用，Windows 上用 DPAPI 加密保存，不写入日志或前端。</p>
          </div>
        </div>
        <div className={`connection-state ${info?.curseforge_configured ? "ok" : "muted"}`}>
          <span className="status-dot">●</span>
          {info?.curseforge_configured
            ? info.curseforge_mode === "proxy"
              ? "通过自建 HTTPS 代理访问，客户端不持有密钥"
              : "已配置本地加密凭据"
            : "未配置；仍可使用 Modrinth"}
        </div>
        <label className="field-label">
          API Key
          <input
            type="password"
            value={key}
            onChange={(event) => setKey(event.target.value)}
            placeholder={info?.curseforge_configured ? "输入新 Key 以替换" : "粘贴 console.curseforge.com 生成的 API Key"}
            autoComplete="off"
          />
        </label>
        <div className="settings-actions">
          <button className="ghost-button" onClick={() => void clearKey()} disabled={!info?.curseforge_configured}>
            移除本地 Key
          </button>
          <button className="primary-button" onClick={() => void saveKey()} disabled={busy === "key" || key.trim().length < 20}>
            {busy === "key" ? <LoaderCircle className="spin" size={17} /> : <Check size={17} />} 保存 Key
          </button>
        </div>
      </section>

      <section className="settings-card">
        <div className="settings-heading">
          <div className="setting-icon">
            <Gamepad2 size={22} />
          </div>
          <div>
            <h3>账户</h3>
            <p>微软正版登录使用设备码流程；需要你自己的 Azure 公共客户端 Client ID。</p>
          </div>
        </div>
        <label className="field-label">
          Azure Client ID
          <div className="inline-field">
            <input
              value={msClientId}
              onChange={(event) => setMsClientId(event.target.value)}
              placeholder="留空使用内置的 Aurora 官方 Client ID（已过审）"
              spellCheck={false}
            />
            <button className="ghost-button" onClick={() => void saveMsClient()}>保存</button>
            <button className="ghost-button" onClick={() => void checkMsClient()} disabled={checkingClient}>
              {checkingClient ? <LoaderCircle className="spin" size={15} /> : <ShieldCheck size={15} />} 验证
            </button>
          </div>
        </label>
        <p className="security-note">
          已内置 Aurora 自有 Azure 应用（ae897ba3-93b3-4998-a4fb-b80bad87b538）并已通过 Mojang
          appID 白名单审核，可直接点击“微软登录”。想用自己的应用时才需要填写：
          账户类型选“个人 Microsoft 账户”，添加 Web 平台重定向 https://www.microsoft.com/link
          并允许公共客户端流，材料见 docs/mce-review-application.md。
        </p>
        <div className="settings-actions">
          <button className="ghost-button" onClick={() => void openAzureApps()}>
            <ExternalLink size={15} /> Azure 应用注册
          </button>
          <button className="ghost-button" onClick={() => void openReview()}>
            <ExternalLink size={15} /> Minecraft 应用审核
          </button>
        </div>
        {clientCheck && <p className="security-note">{clientCheck}</p>}
        <div className="account-list">
          {accounts.length === 0 && <p className="security-note">还没有账户；未添加时会以离线身份 Player 启动。</p>}
          {accounts.map((account) => (
            <div className={`account-row ${account.active ? "active" : ""}`} key={account.id}>
              <div>
                <strong>{account.name}</strong>
                <small>{account.kind === "microsoft" ? "微软正版" : account.kind === "yggdrasil" ? "LittleSkin" : "离线"} · {account.uuid}</small>
              </div>
              {account.active ? (
                <span className="pill mini">当前</span>
              ) : (
                <button
                  className="ghost-button"
                  onClick={() => {
                    void api.setActiveAccount(account.id).then(loadAccounts).catch((error) => onNotice(String(error)));
                  }}
                >
                  切换
                </button>
              )}
              <button
                className="danger-button"
                onClick={() => {
                  void api.removeAccount(account.id).then(loadAccounts).catch((error) => onNotice(String(error)));
                }}
              >
                <Trash2 size={15} />
              </button>
            </div>
          ))}
        </div>
        <div className="inline-field">
          <input
            value={offlineName}
            onChange={(event) => setOfflineName(event.target.value)}
            placeholder="离线用户名（1-16 位字母数字）"
          />
          <button className="ghost-button" onClick={() => void addOffline()} disabled={busy === "offline"}>
            <Plus size={15} /> 添加离线账户
          </button>
          <button className="primary-button" onClick={() => void startMsLogin()} disabled={busy === "ms"}>
            {busy === "ms" ? <LoaderCircle className="spin" size={15} /> : <ShieldCheck size={15} />} 微软登录
          </button>
        </div>
        {deviceCode && (
          <div className="device-code">
            <p>
              浏览器已自动打开；若没有，请访问 <strong>{deviceCode.verification_uri}</strong> 并输入代码：
            </p>
            <div className="user-code">{deviceCode.user_code}</div>
            <div className="settings-actions">
              <button
                className="ghost-button"
                onClick={() => {
                  void navigator.clipboard
                    ?.writeText(deviceCode.user_code)
                    .then(() => onNotice("代码已复制"))
                    .catch(() => onNotice("复制失败，请手动选择代码"));
                }}
              >
                复制代码
              </button>
              <button className="ghost-button" onClick={() => void sysOpen()} disabled={busy === "poll"}>
                <ExternalLink size={15} /> 重新打开网页
              </button>
              <button className="ghost-button" onClick={() => void pollMsLogin()} disabled={busy === "poll"}>
                {busy === "poll" ? <LoaderCircle className="spin" size={15} /> : <RefreshCw size={15} />} 立即检查
              </button>
              <button className="ghost-button" onClick={() => setDeviceCode(null)}>取消登录</button>
            </div>
            <p className="security-note">代码约 15 分钟内有效；登录完成后会自动完成 Xbox 与 Minecraft 认证。</p>
            {pollMessage && <p className="security-note">{pollMessage}</p>}
            {pollHint && (
              <button
                className="ghost-button"
                onClick={() =>
                  void api.openExternal(pollHint).catch((error) => onNotice(String(error)))
                }
              >
                <ExternalLink size={15} /> 打开 Minecraft 商店
              </button>
            )}
          </div>
        )}
        <div className="external-login">
          <h4>LittleSkin 登录（外置 Yggdrasil）</h4>
          <div className="inline-field">
            <button className="primary-button" onClick={() => void startLsOauth()} disabled={lsOauthBusy}>
              {lsOauthBusy ? <LoaderCircle className="spin" size={15} /> : <ShieldCheck size={15} />} 授权登录（推荐）
            </button>
          </div>
          <p className="security-note">
            授权登录走 LittleSkin OAuth 设备代码流，不输入密码。应用回调为
            https://open.littleskin.cn/oauth/callback；官方设备代码流白名单已通过（当前为测试阶段），
            如遇授权问题请反馈给开发者。
          </p>
          <div className="settings-actions">
            <button className="ghost-button" onClick={openLsOauthManage}>
              <ExternalLink size={15} /> LittleSkin 应用管理
            </button>
          </div>
          {lsOauth && (
            <div className="device-code">
              <p>
                浏览器已打开授权页；若没有，请访问 <strong>{lsOauth.verification_uri}</strong> 并输入授权码：
              </p>
              <div className="user-code">{lsOauth.user_code}</div>
              <div className="settings-actions">
                <button className="ghost-button" onClick={copyLsOauthCode}>复制授权码</button>
                <button className="ghost-button" onClick={openLsOauth}>
                  <ExternalLink size={15} /> 重新打开授权页
                </button>
                <button
                  className="ghost-button"
                  onClick={() => {
                    setLsOauth(null);
                    setLsOauthMessage("");
                  }}
                >
                  取消授权
                </button>
              </div>
              <p className="security-note">授权码约 5 分钟内有效；在授权页选择角色后会自动完成登录。</p>
              {lsOauthMessage && <p className="security-note">{lsOauthMessage}</p>}
            </div>
          )}
          <p className="security-note">或使用 LittleSkin 账号密码（传统 Yggdrasil 登录）：</p>
          <div className="inline-field">
            <input
              value={lsUsername}
              onChange={(event) => setLsUsername(event.target.value)}
              placeholder="LittleSkin 邮箱或用户名"
              spellCheck={false}
              autoComplete="username"
            />
            <input
              type="password"
              value={lsPassword}
              onChange={(event) => setLsPassword(event.target.value)}
              placeholder="密码（只发送给 littleskin.cn，不保存）"
              autoComplete="current-password"
            />
            <button className="primary-button" onClick={() => void loginLittleskin()} disabled={lsBusy}>
              {lsBusy ? <LoaderCircle className="spin" size={15} /> : <ShieldCheck size={15} />} 登录
            </button>
          </div>
          {lsProfiles.length > 1 && (
            <div className="inline-field">
              <select value={lsSelected} onChange={(event) => setLsSelected(event.target.value)}>
                {lsProfiles.map((profile) => (
                  <option key={profile.id} value={profile.id}>
                    {profile.name}
                  </option>
                ))}
              </select>
              <button
                className="ghost-button"
                onClick={() => void finishLittleskin()}
                disabled={lsBusy || !lsPendingId}
              >
                使用该角色
              </button>
            </div>
          )}
          <p className="security-note">
            通过 authlib-injector 接入 Yggdrasil；角色与皮肤来自 littleskin.cn。密码不会保存，登录令牌使用 DPAPI 加密存放在本机。
          </p>
        </div>
      </section>

      <section className="settings-card">
        <div className="settings-heading">
          <div className="setting-icon network">
            <Monitor size={22} />
          </div>
          <div>
            <h3>外观</h3>
            <p>极光渐变签名在深色与亮色主题下保持一致；顶栏的日 / 月按钮可一键切换。</p>
          </div>
        </div>
        <label className="field-label">
          界面主题
          <select
            value={settings.ui_theme || "dark"}
            onChange={(event) => void onSave({ ...settings, ui_theme: event.target.value })}
          >
            <option value="dark">深色（默认）</option>
            <option value="light">亮色</option>
            <option value="system">跟随系统</option>
          </select>
        </label>
        <p className="security-note">
          「跟随系统」监听 Windows 深浅色设置自动切换；主题偏好立即保存并即时生效。
        </p>
      </section>

      <section className="settings-card">
        <div className="settings-heading">
          <div className="setting-icon network">
            <Globe2 size={22} />
          </div>
          <div>
            <h3>网络代理</h3>
            <p>所有 API 与资源下载都会使用这里的代理；留空则直连。</p>
          </div>
        </div>
        <label className="field-label">
          代理地址
          <input
            value={proxy}
            onChange={(event) => setProxy(event.target.value)}
            placeholder="http://127.0.0.1:10808"
            spellCheck={false}
          />
        </label>
        <div className="settings-actions">
          <button className="ghost-button" onClick={() => setProxy("http://127.0.0.1:10808")}>
            填入 10808
          </button>
          <button className="ghost-button" onClick={() => void test()} disabled={testing}>
            {testing ? <LoaderCircle className="spin" size={17} /> : <RefreshCw size={16} />} 测试代理
          </button>
          <button className="primary-button" onClick={() => void saveProxy()}>
            <Check size={17} /> 保存网络设置
          </button>
        </div>
        {testResult && <div className="inline-note">{testResult}</div>}
      </section>

      <section className="settings-card">
        <div className="settings-heading">
          <div className="setting-icon network">
            <Download size={22} />
          </div>
          <div>
            <h3>下载与共享目录</h3>
            <p>游戏文件默认下载到实例 game 目录；共享目录只复用只读的 assets、libraries 与 vanilla 版本。</p>
          </div>
        </div>
        <label className="field-label">
          下载源
          <select
            value={downloadSource.startsWith("custom:") ? "custom" : downloadSource}
            onChange={(event) => {
              const value = event.target.value;
              if (value === "custom") {
                // 默认给 Aurora 自建镜像；已存过自定义值则保留原值。
                setDownloadSource(
                  downloadSource.startsWith("custom:") ? downloadSource : "custom:https://mc.elingfeng.com",
                );
              } else {
                setDownloadSource(value);
              }
            }}
          >
            <option value="official">Mojang 官方</option>
            <option value="bmclapi">BMCLAPI 国内镜像</option>
            <option value="auto">自动（探测最优下载源）</option>
            <option value="custom">自定义镜像（MC 镜像站）</option>
          </select>
        </label>
        {downloadSource.startsWith("custom:") && (
          <label className="field-label">
            自定义镜像地址（BMCLAPI 兼容布局，镜像优先、官方兜底）
            <input
              value={downloadSource.slice("custom:".length)}
              onChange={(event) => setDownloadSource(`custom:${event.target.value.trim()}`)}
              placeholder="https://mc.elingfeng.com"
              spellCheck={false}
            />
          </label>
        )}
        <label className="field-label">
          联机共享节点（可选，逗号分隔；留空使用内置默认节点）
          <input
            value={mpPeers}
            onChange={(event) => setMpPeers(event.target.value)}
            placeholder="tcp://public.easytier.cn:11010, tcp://my-node.example:11010"
            spellCheck={false}
          />
        </label>
        <label className="field-label">
          数据目录（账户、实例索引、EasyTier 等缓存的根目录；修改后自动把现有数据复制到新位置，引导配置保留在默认位置）
          <div className="inline-field">
            <input
              value={dataDir}
              onChange={(event) => setDataDir(event.target.value)}
              placeholder="留空使用默认（C 盘 AppData\com.aurora.launcher）"
              spellCheck={false}
            />
            <button
              className="ghost-button"
              onClick={async () => {
                const path = await api.pickFolder();
                if (path) setDataDir(path);
              }}
            >
              浏览
            </button>
          </div>
        </label>
        <label className="field-label">
          实例存储目录（可选；留空时新实例放在数据目录的 instances 下，仅对新实例生效）
          <div className="inline-field">
            <input
              value={instancesDir}
              onChange={(event) => setInstancesDir(event.target.value)}
              placeholder="例如 D:\AuroraInstances"
              spellCheck={false}
            />
            <button
              className="ghost-button"
              onClick={async () => {
                const path = await api.pickFolder();
                if (path) setInstancesDir(path);
              }}
            >
              浏览
            </button>
          </div>
        </label>
        <label className="field-label">
          共享游戏目录（可选）
          <div className="inline-field">
            <input
              value={sharedGameDir}
              onChange={(event) => setSharedGameDir(event.target.value)}
              placeholder="例如 F:\\.xmcl 或 F:\\.minecraft"
              spellCheck={false}
            />
            <button className="ghost-button" onClick={() => void chooseSharedDir()}>浏览</button>
          </div>
        </label>
        <div className="settings-actions">
          <button className="primary-button" onClick={() => void saveDownload()}>
            <Check size={17} /> 保存下载设置
          </button>
        </div>
        <p className="security-note">
          共享目录用于已存在的官方游戏文件，避免重复下载数 GB 的 assets；实例的 mods、saves、config、logs 仍完全隔离。不填则每个实例独立下载。
        </p>
      </section>

      <section className="settings-card">
        <div className="settings-heading">
          <div className="setting-icon network">
            <Trash2 size={22} />
          </div>
          <div>
            <h3>清除游戏缓存</h3>
            <p>删除共享目录与所有实例下的 assets；libraries 一律保留（含原版库与 Forge 等安装器生成的文件）。下次启动会按需重新下载被清理的资源。</p>
          </div>
        </div>
        <div className="settings-actions">
          <button className="ghost-button" onClick={() => void clearCache()} disabled={cacheClearing}>
            {cacheClearing ? <LoaderCircle className="spin" size={17} /> : <Trash2 size={16} />} 清理缓存文件
          </button>
        </div>
        {cacheResult && <div className="inline-note">{cacheResult}</div>}
        <p className="security-note">
          存档、模组、资源包、配置与日志不会被删除；请先关闭正在运行的实例，否则被占用的文件可能清理失败。
        </p>
      </section>

      <section className="settings-card">
        <div className="settings-heading">
          <div className="setting-icon network">
            <Settings2 size={22} />
          </div>
          <div>
            <h3>启动与性能</h3>
            <p>
              原生管线：Rust 并行下载（流式 SHA-1 校验、断点重试）+ JVM 调优，游戏本体仍由 Java 运行；兼容模式完全沿用旧版启动逻辑，便于出问题时回退对比。
            </p>
          </div>
        </div>
        <label className="field-label">
          启动管线
          <select
            value={launchPipeline}
            onChange={(event) => setLaunchPipeline(event.target.value)}
          >
            <option value="native">原生（推荐：并行下载 + 重试 + JVM 优化）</option>
            <option value="compat">兼容（旧版管线，逐项排查问题时使用）</option>
          </select>
        </label>
        {launchPipeline === "native" && (
          <>
            <div className="toggle-row">
              <label className="toggle">
                <input
                  type="checkbox"
                  checked={jvmOptimize}
                  onChange={(event) => setJvmOptimize(event.target.checked)}
                />
                <span>启用 JVM 优化预设（游戏加载与卡顿的大头）</span>
              </label>
            </div>
            <label className="field-label">
              GC 预设
              <select
                value={jvmGc}
                onChange={(event) => setJvmGc(event.target.value)}
                disabled={!jvmOptimize}
              >
                <option value="g1">G1GC（推荐，含 fml 证书修复）</option>
                <option value="zgc">ZGC（JDK 15+，低延迟）</option>
                <option value="off">不注入（仅用版本自带参数）</option>
              </select>
            </label>
            <label className="field-label">
              额外 JVM 参数（空白分隔，如 -XX:+UseStringDeduplication）
              <input
                value={extraJvmArgs}
                onChange={(event) => setExtraJvmArgs(event.target.value)}
                spellCheck={false}
              />
            </label>
            <label className="field-label">
              额外游戏参数（空白分隔，如 --server）
              <input
                value={extraGameArgs}
                onChange={(event) => setExtraGameArgs(event.target.value)}
                spellCheck={false}
              />
            </label>
            <label className="field-label">
              默认窗口尺寸与全屏（启动时以实例显示，可被版本参数覆盖）
              <div className="inline-field">
                <input
                  type="number"
                  min={100}
                  max={7680}
                  value={windowWidth}
                  onChange={(event) => setWindowWidth(event.target.value)}
                />
                <input
                  type="number"
                  min={100}
                  max={4320}
                  value={windowHeight}
                  onChange={(event) => setWindowHeight(event.target.value)}
                />
                <button
                  className={`ghost-button ${windowFullscreen ? "active" : ""}`}
                  onClick={() => setWindowFullscreen(!windowFullscreen)}
                >
                  {windowFullscreen ? "全屏：开" : "全屏：关"}
                </button>
              </div>
            </label>
          </>
        )}
        <div className="toggle-row">
          <label className="toggle">
            <input
              type="checkbox"
              checked={worldBackup}
              onChange={(event) => setWorldBackup(event.target.checked)}
            />
            <span>存档保护：启动前自动快照世界，进世界后读档失败自动回退</span>
          </label>
        </div>
        {worldBackup && (
          <>
            <div className="toggle-row">
              <label className="toggle">
                <input
                  type="checkbox"
                  checked={worldAutoRollback}
                  onChange={(event) => setWorldAutoRollback(event.target.checked)}
                />
                <span>发现存档损坏时自动回退（关闭则只在日志里提醒，去 实例 → 存档 手动回退）</span>
              </label>
            </div>
            <label className="field-label">
              每个世界保留的回退点数量
              <input
                type="number"
                min={1}
                max={50}
                value={worldKeep}
                onChange={(event) => setWorldKeep(event.target.value)}
              />
            </label>
            <label className="field-label">
              单个世界超过此大小则跳过自动快照（MB，手动「存回退点」不受限制）
              <input
                type="number"
                min={16}
                max={262144}
                value={worldMaxMb}
                onChange={(event) => setWorldMaxMb(event.target.value)}
              />
            </label>
          </>
        )}
        <div className="list-heading">
          <span>内置 Java 运行时</span>
          {runtimeOverview && (
            <span className="chip">已缓存 {formatSize(runtimeOverview.total_bytes)}</span>
          )}
        </div>
        <label className="field-label">
          内置策略（Mojang 官方 jlink 精简 runtime，与原版启动器同源，仅本机缓存）
          <select value={runtimeMode} onChange={(event) => setRuntimeMode(event.target.value)}>
            <option value="auto">自动：系统没有合适 Java 时才下载（推荐）</option>
            <option value="managed">内置优先：始终用自带 runtime，忽略系统 Java</option>
            <option value="off">关闭：只用本机已安装的 Java</option>
          </select>
        </label>
        {runtimeOverview && !runtimeOverview.supported && (
          <div className="inline-note">
            当前平台（{runtimeOverview.os_key || "未知"}）没有官方 runtime 索引，仍按系统 Java 启动。
          </div>
        )}
        {runtimeOverview && (
          <>
            <div className="chip-row">
              {runtimeOverview.options.map((option) => (
                <button
                  key={option.component}
                  className="ghost-button small"
                  disabled={
                    !runtimeOverview.supported ||
                    runtimeBusy !== "" ||
                    (option.installed && option.working) ||
                    runtimeMode === "off"
                  }
                  onClick={() => void installRuntime(option.component)}
                >
                  {runtimeBusy === option.component ? (
                    <LoaderCircle className="spin" size={14} />
                  ) : option.installed && option.working ? (
                    <ShieldCheck size={14} />
                  ) : (
                    <Download size={14} />
                  )}{" "}
                  {option.installed
                    ? `${option.label}（Java ${option.major}）${option.working ? "已就绪" : "需重装"}`
                    : `下载 ${option.label}（Java ${option.major}）`}
                </button>
              ))}
            </div>
            {runtimeBusy && runtimeLine && <div className="inline-note">{runtimeLine}</div>}
            {runtimeOverview.installed.length > 0 ? (
              <div className="update-list">
                {runtimeOverview.installed.map((info) => (
                  <div className="update-item backup-item" key={`${info.component}-${info.version}`}>
                    <div className="update-main">
                      <span className="update-name">
                        Java {info.major} · {info.component}
                        <em className="update-pill">{info.working ? "可用" : "自检失败"}</em>
                      </span>
                      <span className="update-meta">
                        {info.version} · {info.files} 个文件 · {formatSize(info.bytes)}
                      </span>
                      <span className="update-meta">{info.java}</span>
                    </div>
                    <div className="content-actions">
                      <button
                        className="danger-button small"
                        disabled={runtimeBusy !== ""}
                        onClick={() => void removeRuntime(info.component)}
                      >
                        <Trash2 size={14} /> 删除
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            ) : (
              <div className="inline-note">
                还没有缓存内置运行时。下载一次即长期复用（「清除游戏缓存」不会删除），之后即使换机器或系统里没装
                Java，也能直接启动对应版本。
              </div>
            )}
          </>
        )}
        <div className="settings-actions">
          <button className="primary-button" onClick={() => void saveLaunch()}>
            <Check size={17} /> 保存启动设置
          </button>
        </div>
      </section>

      <AiCard settings={settings} onNotice={onNotice} />

      <section className="settings-card">
        <div className="settings-heading">
          <div className="setting-icon sakura">
            <Sparkles size={22} />
          </div>
          <div>
            <h3>樱花二次元主题</h3>
            <p>随机二次元背景；默认关闭。背景会加模糊与深色遮罩，加载失败自动回退默认主题。</p>
          </div>
        </div>
        <div className="toggle-row">
          <label className="toggle">
            <input
              type="checkbox"
              checked={sakuraEnabled}
              onChange={(event) => void toggleSakura(event.target.checked)}
            />
            <span>启用随机樱花背景</span>
          </label>
          {sakuraEnabled && (
            <button className="ghost-button" onClick={() => void onRefreshSakura()}>
              <RefreshCw size={15} /> 换一张
            </button>
          )}
        </div>
        <label className="field-label">
          随机图接口（可选；留空使用内置源池 dmoe.cc / paugram / alcy 随机轮换，也可换成你信任的单一接口，必须 https）
          <input
            value={sakuraSource}
            onChange={(event) => setSakuraSource(event.target.value)}
            placeholder="留空使用内置源池，或填 https://…/random.php"
            spellCheck={false}
          />
        </label>
        <p className="security-note">
          随机图接口不受本项目控制：返回的图片无法预先审核，可能包含不适宜内容；请求也会把你的 IP 暴露给该第三方服务。界面已用模糊与深色遮罩弱化背景，加载失败时自动回退默认主题；介意这些风险请保持关闭或换成自建接口。
        </p>
        {sakura && (
          <div className="sakura-preview">
            <img src={sakura} alt="樱花主题预览" />
          </div>
        )}
      </section>

      <section className="settings-card">
        <div className="settings-heading">
          <div className="setting-icon">
            <Settings2 size={22} />
          </div>
          <div>
            <h3>关于</h3>
            <p>{info?.name ?? "Aurora Launcher"} {info?.version ?? ""}</p>
          </div>
        </div>
        <div className="about-grid">
          <span>数据目录</span>
          <strong>{info?.data_dir ?? "-"}</strong>
          <span>地区限制</span>
          <strong>{info?.region_locked ? "当前发行版已限制下载" : "无限制"}</strong>
        </div>
        <div className="settings-actions" style={{ justifyContent: "flex-start" }}>
          <button
            className="ghost-button"
            onClick={() => void runUpdateCheck()}
            disabled={updateBusy}
          >
            {updateBusy ? <LoaderCircle className="spin" size={15} /> : <RefreshCw size={15} />} 检查更新
          </button>
          {updateCheck?.update_available &&
            updateCheck.assets.map((asset) => (
              <button
                key={asset.name}
                className="ghost-button"
                onClick={() => void downloadUpdateAsset(asset)}
                disabled={updateBusy}
              >
                <Download size={15} /> 下载{updateAssetLabel(asset.kind)} ·{" "}
                {formatBytes(asset.size)}
              </button>
            ))}
          {updateCheck?.update_available && (
            <>
              <button className="ghost-button" onClick={() => void api.openUpdateFolder()}>
                <FolderOpen size={15} /> 打开更新目录
              </button>
              {updateCheck.release_url && (
                <button
                  className="ghost-button"
                  onClick={() => void api.openExternal(updateCheck.release_url)}
                >
                  <ExternalLink size={15} /> Release 页
                </button>
              )}
            </>
          )}
        </div>
        {updateResult && <p className="security-note">{updateResult}</p>}
        {updateProgress && (
          <div className="download-progress">
            <div className="progress-track">
              <div
                className="progress-fill"
                style={{
                  width: `${
                    updateProgress.total > 0
                      ? Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))
                      : 0
                  }%`,
                }}
              />
            </div>
            <span>
              更新下载
              {updateProgress.total > 0
                ? ` · ${Math.round((updateProgress.downloaded / updateProgress.total) * 100)}% · ${formatBytes(updateProgress.downloaded)} / ${formatBytes(updateProgress.total)}`
                : ""}
            </span>
          </div>
        )}
        {updateDone && <p className="security-note">{updateDone}</p>}
        {updateCheck?.update_available && updateCheck.notes && (
          <details>
            <summary>该版本更新内容</summary>
            <pre className="security-note" style={{ whiteSpace: "pre-wrap" }}>
              {updateCheck.notes}
            </pre>
          </details>
        )}
      </section>
    </div>
  );
}

/* 扩展名 → MIME；WebView2 对无类型的 Blob 嗅探不可靠，带上更稳 */
const AUDIO_MIME: Record<string, string> = {
  mp3: "audio/mpeg",
  flac: "audio/flac",
  ogg: "audio/ogg",
  opus: "audio/ogg",
  wav: "audio/wav",
  m4a: "audio/mp4",
  aac: "audio/aac",
};

/* LRC 解析：多时间戳行展开成多条；无时间戳的行 t=-2（纯文本整段展示，不参与滚动高亮） */
function parseLrc(text: string): { t: number; text: string }[] {
  const out: { t: number; text: string }[] = [];
  for (const raw of text.split(/\r?\n/)) {
    const stamps = [...raw.matchAll(/\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]/g)];
    const body = raw.replace(/\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]/g, "").trim();
    if (stamps.length) {
      for (const m of stamps) {
        const frac = m[3] ? Number(m[3].padEnd(3, "0")) / 1000 : 0;
        out.push({ t: Number(m[1]) * 60 + Number(m[2]) + frac, text: body });
      }
    } else if (body) {
      out.push({ t: -2, text: body });
    }
  }
  out.sort((a, b) => a.t - b.t);
  return out;
}

/* 曲名规范化（本地匹配）：去空白、小写、去扩展名 */
function normTrackName(s: string): string {
  return s.toLowerCase().replace(/\s+/g, "").replace(/\.(mp3|flac|ogg|wav|m4a|aac|opus)$/i, "");
}

/* 歌单在线播放的来源上下文：平台 / 曲目列表（引用相等用于高亮）/ 当前下标 */
type RemotePlaying = { platform: string; list: PlaylistTrack[]; index: number };

function MusicDeck({ onNotice }: { onNotice: (message: string) => void }) {
  const [tracks, setTracks] = useState<MusicTrack[]>([]);
  const [cur, setCur] = useState(-1);
  const [playing, setPlaying] = useState(false);
  const [title, setTitle] = useState("未播放");
  const [pos, setPos] = useState({ cur: 0, end: 0 });
  const [loading, setLoading] = useState(false);
  const [vol, setVol] = useState(80);
  /* 清空曲库的两段式确认 */
  const [confirmClear, setConfirmClear] = useState(false);
  /* 曲目右键菜单 */
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number; index: number } | null>(null);
  /* 歌词：结果 + 解析行 + 当前行索引 */
  const [lyr, setLyr] = useState<LyricsResult | null>(null);
  const [lyrLines, setLyrLines] = useState<{ t: number; text: string }[]>([]);
  const [lyrIdx, setLyrIdx] = useState(-1);
  const [lyrLoading, setLyrLoading] = useState(false);
  const lyrRetryRef = useRef("");
  /* 其他平台歌单：链接输入 / 抓取预览 / 收藏列表 / 展开的收藏卡 */
  const [plUrl, setPlUrl] = useState("");
  const [plBusy, setPlBusy] = useState(false);
  const [plPreview, setPlPreview] = useState<RemotePlaylist | null>(null);
  const [savedPl, setSavedPl] = useState<SavedPlaylist[]>([]);
  const [plOpenId, setPlOpenId] = useState("");
  /* 歌单在线播放：无本地文件的曲目走平台试听流（cur 恒为 -1） */
  const [remote, setRemote] = useState<RemotePlaying | null>(null);

  const audioRef = useRef<HTMLAudioElement | null>(null);
  const curLineRef = useRef<HTMLDivElement | null>(null);
  const urlRef = useRef("");
  const ctxRef = useRef<AudioContext | null>(null);
  const analyserRef = useRef<AnalyserNode | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const barsRef = useRef<HTMLDivElement | null>(null);
  const modeRef = useRef(0);
  /* 在线播放镜像到 ref：onEnded/step 的监听闭包读它，避免重新注册监听 */
  const remoteRef = useRef<RemotePlaying | null>(null);
  /* 点播序号：快速连点时旧请求作废，不覆盖新 src */
  const playSeqRef = useRef(0);
  const applyRemote = (r: RemotePlaying | null) => {
    remoteRef.current = r;
    setRemote(r);
  };

  const loadTrack = useCallback(
    async (index: number) => {
      const tr = tracks[index];
      if (!tr) return;
      applyRemote(null);
      setLoading(true);
      try {
        // 分块读回音频字节，拼成 Blob 播放。
        let offset = 0;
        const parts: Uint8Array[] = [];
        for (;;) {
          const chunk = await api.musicRead(tr.file, offset);
          if (!chunk.data) break;
          const bin = atob(chunk.data);
          const bytes = new Uint8Array(bin.length);
          for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
          parts.push(bytes);
          offset = chunk.offset;
          if (offset >= chunk.total) break;
        }
        const ext = tr.file.slice(tr.file.lastIndexOf(".") + 1).toLowerCase();
        const blob = new Blob(parts as BlobPart[], { type: AUDIO_MIME[ext] ?? "audio/mpeg" });
        if (urlRef.current) URL.revokeObjectURL(urlRef.current);
        urlRef.current = URL.createObjectURL(blob);
        const audio = audioRef.current;
        if (!audio) return;
        setCur(index);
        setTitle(tr.name);
        // 歌词与音频并行获取：先不带时长查一遍，拿到时长后（见下方 effect）重试一次。
        setLyr(null);
        setLyrLines([]);
        setLyrIdx(-1);
        lyrRetryRef.current = "";
        setLyrLoading(true);
        api
          .musicLyrics(tr.file, 0)
          .then((r) => {
            setLyr(r);
            setLyrLines(r.lrc ? parseLrc(r.lrc) : []);
          })
          .catch(() => setLyr(null))
          .finally(() => setLyrLoading(false));
        // 换 src 后等 canplay 再 play：立即 play 会因 readyState=0 被
        // 静默 stall（自动播放下一首失效的根因）。
        audio.src = urlRef.current;
        const onCanPlay = () => {
          audio.removeEventListener("error", onError);
          audio.play().catch(() => {
            setPlaying(false);
            onNotice(`已就绪：${tr.name}，点播放继续`);
          });
        };
        // 解码失败（坏文件/不支持编码）不能无声卡死，给出提示。
        const onError = () => {
          audio.removeEventListener("canplay", onCanPlay);
          onNotice(`无法解码音频文件：${tr.name}`);
        };
        audio.addEventListener("canplay", onCanPlay, { once: true });
        audio.addEventListener("error", onError, { once: true });
        audio.load();
      } catch (error) {
        onNotice(String(error));
      } finally {
        setLoading(false);
      }
    },
    [tracks, onNotice],
  );

  const refresh = useCallback(async () => {
    try {
      setTracks(await api.musicList());
    } catch (error) {
      onNotice(String(error));
    }
  }, [onNotice]);

  useEffect(() => {
    void refresh();
    return () => {
      if (urlRef.current) URL.revokeObjectURL(urlRef.current);
    };
  }, [refresh]);

  const importMusic = async () => {
    try {
      const paths = await api.pickMusicFiles();
      if (!paths.length) return;
      const added = await api.musicImport(paths);
      await refresh();
      onNotice(added.length ? `已导入 ${added.length} 首音乐` : "所选文件没有可导入的音频");
    } catch (error) {
      onNotice(String(error));
    }
  };

  /* 清空曲库：两段式确认（4 秒内再点一次），不用系统对话框 */
  const clearLibrary = async () => {
    if (!confirmClear) {
      setConfirmClear(true);
      setTimeout(() => setConfirmClear(false), 4000);
      return;
    }
    setConfirmClear(false);
    try {
      const n = await api.musicClear();
      audioRef.current?.pause();
      setPlaying(false);
      setCur(-1);
      setTitle("未播放");
      setLyr(null);
      setLyrLines([]);
      setLyrIdx(-1);
      setPlPreview(null);
      await refresh();
      onNotice(`已清空曲库（删除 ${n} 首）`);
    } catch (error) {
      onNotice(String(error));
    }
  };

  /* 右键菜单：点击任意处 / 失焦 / Esc 关闭 */
  useEffect(() => {
    if (!ctxMenu) return;
    const close = () => setCtxMenu(null);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    window.addEventListener("click", close);
    window.addEventListener("blur", close);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("blur", close);
      window.removeEventListener("keydown", onKey);
    };
  }, [ctxMenu]);

  const removeTrack = async (file: string) => {
    try {
      await api.musicDelete(file);
      if (tracks[cur]?.file === file) {
        audioRef.current?.pause();
        setPlaying(false);
        setCur(-1);
        setTitle("未播放");
      }
      await refresh();
    } catch (error) {
      onNotice(String(error));
    }
  };

  /* 其他平台歌单：抓取 / 收藏 / 删除 */
  const refreshPlaylists = useCallback(async () => {
    try {
      setSavedPl(await api.playlistsList());
    } catch (error) {
      onNotice(String(error));
    }
  }, [onNotice]);

  useEffect(() => {
    void refreshPlaylists();
  }, [refreshPlaylists]);

  const fetchPlaylist = async () => {
    if (!plUrl.trim() || plBusy) return;
    setPlBusy(true);
    try {
      const p = await api.playlistFetch(plUrl);
      setPlPreview(p);
      onNotice(`已获取歌单「${p.name}」共 ${p.tracks.length} 首`);
    } catch (error) {
      onNotice(String(error));
    } finally {
      setPlBusy(false);
    }
  };

  const savePlaylist = async () => {
    if (!plPreview) return;
    try {
      await api.playlistSave(plPreview, plUrl);
      await refreshPlaylists();
      onNotice(`已收藏歌单「${plPreview.name}」`);
    } catch (error) {
      onNotice(String(error));
    }
  };

  const removePlaylist = async (id: string) => {
    try {
      await api.playlistDelete(id);
      if (plOpenId === id) setPlOpenId("");
      await refreshPlaylists();
    } catch (error) {
      onNotice(String(error));
    }
  };

  /* 本地曲库匹配：精确 → 互相包含（Live / Remix 括注差异） */
  const findLocalMatch = (name: string): number => {
    const n = normTrackName(name);
    if (!n) return -1;
    const exact = tracks.findIndex((t) => normTrackName(t.name) === n);
    if (exact >= 0) return exact;
    return tracks.findIndex((t) => {
      const tn = normTrackName(t.name);
      return tn.length > 0 && (tn.includes(n) || n.includes(tn));
    });
  };

  /* 点歌单里的「缺歌」行：走平台在线试听流（Rust 解析直链并缓存 → 分块读回 → Blob）。
     无需本地有歌；QQ 无版权曲后端会自动换网易云同名曲。 */
  const loadRemoteTrack = useCallback(
    async (platform: string, list: PlaylistTrack[], index: number) => {
      if (!list.length) return;
      const idx = ((index % list.length) + list.length) % list.length;
      const t = list[idx];
      const seq = ++playSeqRef.current;
      setLoading(true);
      try {
        const meta = await api.musicStreamOpen(platform, t.id ?? "", t.name, t.artist, t.duration_sec);
        // 分块读回音频字节，拼成 Blob 播放（与本地曲目同一管线）。
        let offset = 0;
        const parts: Uint8Array[] = [];
        for (;;) {
          const chunk = await api.musicStreamChunk(meta.stream_id, offset);
          if (!chunk.data) break;
          const bin = atob(chunk.data);
          const bytes = new Uint8Array(bin.length);
          for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
          parts.push(bytes);
          offset = chunk.offset;
          if (offset >= chunk.total) break;
        }
        if (seq !== playSeqRef.current) return;
        const audio = audioRef.current;
        if (!audio) return;
        if (urlRef.current) URL.revokeObjectURL(urlRef.current);
        urlRef.current = URL.createObjectURL(new Blob(parts as BlobPart[], { type: meta.mime || "audio/mpeg" }));
        setCur(-1);
        applyRemote({ platform, list, index: idx });
        setTitle(t.name);
        // 歌词与音频并行获取：无本地文件可读内嵌，按歌名/歌手查；
        // 拿到时长后的重试由下方 effect 负责（与本地曲目同机制）。
        setLyr(null);
        setLyrLines([]);
        setLyrIdx(-1);
        setLyrLoading(true);
        api
          .musicLyricsRemote(platform, t.id ?? "", t.name, t.artist, 0)
          .then((r) => {
            setLyr(r);
            setLyrLines(r.lrc ? parseLrc(r.lrc) : []);
          })
          .catch(() => setLyr(null))
          .finally(() => setLyrLoading(false));
        // 换 src 后等 canplay 再 play：立即 play 会因 readyState=0 被静默 stall。
        audio.src = urlRef.current;
        const onCanPlay = () => {
          audio.removeEventListener("error", onError);
          audio.play().catch(() => {
            setPlaying(false);
            onNotice(`已就绪：${t.name}，点播放继续`);
          });
        };
        const onError = () => {
          audio.removeEventListener("canplay", onCanPlay);
          onNotice(`无法播放在线流：${t.name}`);
        };
        audio.addEventListener("canplay", onCanPlay, { once: true });
        audio.addEventListener("error", onError, { once: true });
        audio.load();
      } catch (error) {
        if (seq === playSeqRef.current) onNotice(String(error));
      } finally {
        if (seq === playSeqRef.current) setLoading(false);
      }
    },
    [onNotice],
  );

  /* 拿到音频时长后，若首轮没找到歌词，带时长重试一次（提高 LRCLIB 匹配率）。
     在线曲目同样适用：重试键换成 平台:id:歌名。 */
  useEffect(() => {
    if (!lyr || lyr.source !== "none" || lyrLoading || pos.end <= 1) return;
    const r = remoteRef.current;
    if (r) {
      const t = r.list[r.index];
      if (!t) return;
      const key = `${r.platform}:${t.id ?? ""}:${t.name}`;
      if (lyrRetryRef.current === key) return;
      lyrRetryRef.current = key;
      setLyrLoading(true);
      api
        .musicLyricsRemote(r.platform, t.id ?? "", t.name, t.artist, pos.end)
        .then((res) => {
          setLyr(res);
          setLyrLines(res.lrc ? parseLrc(res.lrc) : []);
        })
        .catch(() => setLyr(null))
        .finally(() => setLyrLoading(false));
      return;
    }
    const tr = tracks[cur];
    if (!tr || lyrRetryRef.current === tr.file) return;
    lyrRetryRef.current = tr.file;
    setLyrLoading(true);
    api
      .musicLyrics(tr.file, pos.end)
      .then((r2) => {
        setLyr(r2);
        setLyrLines(r2.lrc ? parseLrc(r2.lrc) : []);
      })
      .catch(() => setLyr(null))
      .finally(() => setLyrLoading(false));
  }, [pos.end, lyr, lyrLoading, tracks, cur]);

  /* 同步歌词：随播放进度滚动高亮 */
  useEffect(() => {
    if (!lyr?.synced || !lyrLines.length) return;
    let idx = -1;
    for (let i = 0; i < lyrLines.length; i++) {
      if (lyrLines[i].t <= pos.cur) idx = i;
      else break;
    }
    setLyrIdx(idx);
  }, [pos.cur, lyr, lyrLines]);

  useEffect(() => {
    if (lyrIdx >= 0 && curLineRef.current) {
      curLineRef.current.scrollIntoView({ block: "center", behavior: "smooth" });
    }
  }, [lyrIdx]);

  const toggle = () => {
    const audio = audioRef.current;
    if (!audio) return;
    // 没有任何播放上下文才从本地曲库第一首开始；在线播放中直接续播。
    if (cur < 0 && !remoteRef.current) {
      if (tracks.length) void loadTrack(0);
      return;
    }
    if (audio.paused) {
      void audio.play();
      setPlaying(true);
    } else {
      audio.pause();
      setPlaying(false);
    }
  };

  const step = (delta: number) => {
    // 在线播放中：在歌单内切曲（自动续播由 onEnded 走同一条路）。
    const r = remoteRef.current;
    if (r) {
      void loadRemoteTrack(r.platform, r.list, r.index + delta);
      return;
    }
    if (!tracks.length) return;
    const nextIndex = (cur + delta + tracks.length) % tracks.length;
    void loadTrack(nextIndex);
  };

  /* Web Audio 图 + 可视化循环 */
  useEffect(() => {
    const audio = audioRef.current;
    if (!audio) return;
    let raf = 0;
    let ctx: AudioContext | null = null;
    let analyser: AnalyserNode | null = null;
    const ensureGraph = () => {
      if (ctx) return;
      try {
        ctx = new AudioContext();
        const source = ctx.createMediaElementSource(audio);
        analyser = ctx.createAnalyser();
        analyser.fftSize = 2048;
        analyser.smoothingTimeConstant = 0.82;
        source.connect(analyser);
        analyser.connect(ctx.destination);
        ctxRef.current = ctx;
        analyserRef.current = analyser;
      } catch {
        ctx = null;
      }
    };
    const onPlay = () => {
      ensureGraph();
      if (ctx?.state === "suspended") void ctx.resume();
      setPlaying(true);
    };
    const onPause = () => setPlaying(false);
    const onEnded = () => {
      step(1);
      // 自动切曲 play 被 stall 时兜底重播当前曲。
      setTimeout(() => {
        if (audio.paused && !audio.ended) audio.play().catch(() => {});
      }, 500);
    };
    const onTime = () => {
      if (isFinite(audio.duration)) {
        setPos({ cur: audio.currentTime, end: audio.duration });
      }
    };
    audio.addEventListener("play", onPlay);
    audio.addEventListener("pause", onPause);
    audio.addEventListener("ended", onEnded);
    audio.addEventListener("timeupdate", onTime);

    const canvas = canvasRef.current;
    const vctx = canvas?.getContext("2d") ?? null;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    let W = 0, H = 0;
    const resize = () => {
      if (!canvas) return;
      const r = canvas.getBoundingClientRect();
      W = Math.floor(r.width); H = Math.floor(r.height);
      canvas.width = Math.floor(W * dpr); canvas.height = Math.floor(H * dpr);
      vctx?.setTransform(dpr, 0, 0, dpr, 0, 0);
    };
    resize();
    window.addEventListener("resize", resize);

    const freq = new Uint8Array(1024);
    // 频谱画笔色跟随主题：CSS 变量在 :root / [data-theme=light] 中定义，
    // 每帧读取（一次 getComputedStyle，开销可忽略），主题切换即时生效。
    const viz = (name: string, fallback: string) =>
      getComputedStyle(document.documentElement).getPropertyValue(name).trim() || fallback;
    const loop = (t: number) => {
      raf = requestAnimationFrame(loop);
      if (!vctx || !canvas) return;
      const cGrid = viz("--viz-grid", "rgba(95,232,255,.05)");
      const cTop = viz("--viz-bar-top", "rgba(95,232,255,.95)");
      const cMid = viz("--viz-bar-mid", "rgba(126,150,255,.75)");
      const cLow = viz("--viz-bar-low", "rgba(143,124,255,.28)");
      const cCap = viz("--viz-cap", "rgba(205,246,255,.7)");
      const cBase = viz("--viz-base", "rgba(95,232,255,.35)");
      vctx.clearRect(0, 0, W, H);
      vctx.strokeStyle = cGrid;
      vctx.lineWidth = 1;
      for (let gx = 0; gx < W; gx += 44) { vctx.beginPath(); vctx.moveTo(gx, 0); vctx.lineTo(gx, H); vctx.stroke(); }
      for (let gy = 0; gy < H; gy += 44) { vctx.beginPath(); vctx.moveTo(0, gy); vctx.lineTo(W, gy); vctx.stroke(); }

      const an = analyserRef.current;
      if (an) an.getByteFrequencyData(freq);
      const playing2 = !audio.paused;
      const energy = playing2 && an ? freq.slice(2, 24).reduce((a, b) => a + b, 0) / (22 * 255) : 0.05;

      const bars = 56, gap = 3;
      const bw = (W - gap * (bars - 1)) / bars;
      for (let b = 0; b < bars; b++) {
        const lo = Math.floor(b * 2.2);
        const v = playing2 && an
          ? freq.slice(lo, lo + 3).reduce((a, x) => a + x, 0) / (3 * 255)
          : 0.05 + 0.04 * Math.sin(t / 700 + b / 4);
        const bh = Math.max(3, v * (H - 52));
        const x = b * (bw + gap), y = H - 26 - bh;
        const grad = vctx.createLinearGradient(0, y, 0, H - 26);
        grad.addColorStop(0, cTop);
        grad.addColorStop(0.6, cMid);
        grad.addColorStop(1, cLow);
        vctx.fillStyle = grad;
        vctx.fillRect(x, y, bw, bh);
        vctx.fillStyle = cCap;
        vctx.fillRect(x, y - 3, bw, 2);
      }
      vctx.fillStyle = cBase;
      vctx.fillRect(0, H - 25, W, 1.4);

      if (barsRef.current) {
        Array.from(barsRef.current.children).forEach((el, i) => {
          const el2 = el as HTMLElement;
          const lo = 2 + i * 3;
          const v = playing2 && an
            ? freq.slice(lo, lo + 3).reduce((a, x) => a + x, 0) / (3 * 255)
            : 0.12;
          el2.style.height = Math.max(10, Math.min(100, v * 160)).toFixed(0) + "%";
        });
      }
      void energy;
    };
    raf = requestAnimationFrame(loop);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener("resize", resize);
      audio.removeEventListener("play", onPlay);
      audio.removeEventListener("pause", onPause);
      audio.removeEventListener("ended", onEnded);
      audio.removeEventListener("timeupdate", onTime);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tracks, cur]);

  const fmt = (sec: number) => {
    if (!isFinite(sec)) return "0:00";
    const m = Math.floor(sec / 60), s = Math.floor(sec % 60);
    return `${m}:${s < 10 ? "0" : ""}${s}`;
  };

  return (
    <div className="page-stack">
      <section className="section-heading">
        <div>
          <span className="eyebrow">SOUND DECK</span>
          <h3>音乐舱</h3>
          <p className="section-subtitle">
            导入你喜欢的本地音乐（mp3 / flac / ogg / wav 等），文件复制到启动器数据目录持久保存，仅在本机播放。
          </p>
        </div>
        <div className="heading-actions">
          <button className="primary-button" onClick={() => void importMusic()}>
            <Plus size={16} /> 导入音乐
          </button>
          {tracks.length > 0 && (
            <button
              className={`ghost-button ${confirmClear ? "danger-flash" : ""}`}
              onClick={() => void clearLibrary()}
              title="删除曲库中的全部音频文件"
            >
              <Trash2 size={16} /> {confirmClear ? "再点一次确认清空" : "清空曲库"}
            </button>
          )}
        </div>
      </section>

      <div className="music-grid">
        <div className="music-panel">
          <div className="panel-h">
            <span className="led" />
            VISUALIZER · SPECTRUM
          </div>
          <div className="viz">
            <canvas ref={canvasRef} />
          </div>
          <div className="now">
            <div className={`disc ${playing ? "spinning" : ""}`}>✦</div>
            <div className="now-meta">
              <div className="now-title" title={title}>{title}</div>
              <div className="now-artist">
                {loading ? "加载中…" : playing ? "PLAYING" : cur >= 0 ? "PAUSED" : "STANDBY"} · LOCAL FILE
              </div>
              <div className="bars" ref={barsRef} aria-hidden="true" />
            </div>
          </div>
          <div className="ctrl">
            <button className="ghost-button" onClick={() => step(-1)} title="上一首">⏮</button>
            <button className="primary-button" onClick={toggle} title="播放 / 暂停">
              {playing ? "⏸" : "▶"}
            </button>
            <button className="ghost-button" onClick={() => step(1)} title="下一首">⏭</button>
            <div className="seek">
              <span>{fmt(pos.cur)}</span>
              <input
                type="range"
                min={0}
                max={1000}
                value={pos.end ? (pos.cur / pos.end) * 1000 : 0}
                style={{ ["--p" as string]: pos.end ? `${(pos.cur / pos.end) * 100}%` : "0%" }}
                onChange={(e) => {
                  const audio = audioRef.current;
                  if (audio && isFinite(audio.duration)) {
                    audio.currentTime = (Number(e.target.value) / 1000) * audio.duration;
                  }
                }}
              />
              <span>{fmt(pos.end)}</span>
            </div>
            <div className="vol">
              VOL
              <input
                type="range"
                min={0}
                max={100}
                value={vol}
                style={{ ["--p" as string]: `${vol}%` }}
                onChange={(e) => {
                  const v = Number(e.target.value);
                  setVol(v);
                  if (audioRef.current) audioRef.current.volume = v / 100;
                }}
              />
            </div>
          </div>
          <div className="lyrics-wrap">
            <div className="panel-h sub">
              <span className="led" />
              LYRICS{lyr && lyr.source !== "none" ? ` · ${lyr.source.toUpperCase()}` : ""}
            </div>
            {lyrLoading ? (
              <div className="lyrics">
                <div className="lyric-line cur">正在获取歌词…</div>
              </div>
            ) : lyr && lyr.lrc ? (
              <div className="lyrics">
                {lyrLines.map((ln, i) => (
                  <div
                    key={i}
                    ref={lyr.synced && i === lyrIdx ? curLineRef : undefined}
                    className={`lyric-line ${lyr.synced && i === lyrIdx ? "cur" : ""} ${lyr.synced ? "" : "plain"}`}
                  >
                    {ln.text || "♪ ♪ ♪"}
                  </div>
                ))}
              </div>
            ) : (
              <div className="lyrics">
                <div className="lyric-hint">
                  未找到歌词 · 自动匹配顺序：文件内嵌 → LRCLIB → 网易云
                </div>
              </div>
            )}
          </div>
          <audio ref={audioRef} hidden />
        </div>

        <div className="music-panel">
          <div className="panel-h">
            <span className="led" />
            PLAYLIST · {tracks.length} TRACKS
          </div>
          {tracks.length === 0 ? (
            <div className="content-empty">
              曲库为空——点上方「导入音乐」选择你喜欢的音频文件
            </div>
          ) : (
            <div className="track-list">
              {tracks.map((tr, i) => (
                <div
                  key={tr.file}
                  className={`track-row ${i === cur ? "cur" : ""}`}
                  onClick={() => void loadTrack(i)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    setCtxMenu({ x: e.clientX, y: e.clientY, index: i });
                  }}
                >
                  <span className="track-no">{i === cur ? "♪" : String(i + 1).padStart(2, "0")}</span>
                  <span className="track-name" title={tr.file}>{tr.name}</span>
                  <span className="track-size">{(tr.size / 1024 / 1024).toFixed(1)} MB</span>
                  <button
                    className="track-rm"
                    title="移除"
                    onClick={(e) => {
                      e.stopPropagation();
                      void removeTrack(tr.file);
                    }}
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
              ))}
            </div>
          )}
          <p className="security-note">
            音乐文件复制到数据目录 <code>music/</code> 下，仅在本机播放，不上传；上限 2000 首、单首 200 MB。
            右键曲目可播放 / 删除。
          </p>
        </div>
      </div>

      {ctxMenu && (() => {
        const tr = tracks[ctxMenu.index];
        if (!tr) return null;
        const MENU_H = 84;
        const y = Math.min(ctxMenu.y, window.innerHeight - MENU_H - 8);
        return (
          <div className="ctx-menu" style={{ left: ctxMenu.x, top: y }} onClick={(e) => e.stopPropagation()}>
            <div className="ctx-title" title={tr.name}>{tr.name}</div>
            <button onClick={() => { void loadTrack(ctxMenu.index); setCtxMenu(null); }}>播放</button>
            <button
              className="danger"
              onClick={() => { void removeTrack(tr.file); setCtxMenu(null); }}
            >
              删除
            </button>
          </div>
        );
      })()}

      <div className="music-panel span-2">
        <div className="panel-h">
          <span className="led" />
          PLAYLIST LINK · 其他平台歌单
        </div>
        <div className="pl-import">
          <input
            className="content-search"
            value={plUrl}
            onChange={(event) => setPlUrl(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") void fetchPlaylist();
            }}
            placeholder="粘贴网易云音乐 / QQ 音乐分享链接或口令文本（支持短链），回车获取"
            spellCheck={false}
          />
          <button
            className="primary-button"
            onClick={() => void fetchPlaylist()}
            disabled={plBusy || !plUrl.trim()}
          >
            {plBusy ? <LoaderCircle className="spin" size={15} /> : <Plus size={15} />} 获取歌单
          </button>
        </div>
        {plPreview && (
          <div className="pl-card">
            <div className="pl-head">
              {plPreview.cover ? (
                <img className="pl-cover" src={plPreview.cover} alt="" />
              ) : (
                <div className="pl-cover ph">♫</div>
              )}
              <div className="pl-meta">
                <div className="pl-name">{plPreview.name}</div>
                <div className="pl-sub">
                  {plPreview.platform === "qq" ? "QQ 音乐" : "网易云音乐"} · {plPreview.tracks.length} 首 · 本地{" "}
                  {plPreview.tracks.filter((t) => findLocalMatch(t.name) >= 0).length} · 在线{" "}
                  {plPreview.tracks.filter((t) => findLocalMatch(t.name) < 0).length}
                </div>
              </div>
              <button className="ghost-button" onClick={() => void savePlaylist()}>
                <Plus size={14} /> 收藏歌单
              </button>
              <button className="ghost-button" onClick={() => setPlPreview(null)} title="关闭预览">
                <X size={14} />
              </button>
            </div>
            <div className="pl-tracks">
              {plPreview.tracks.map((t, i) => {
                const local = findLocalMatch(t.name);
                const isCur = remote?.list === plPreview.tracks && remote.index === i;
                return (
                  <div
                    key={`${t.name}-${i}`}
                    className={`pl-row ${local >= 0 ? "hit" : "onl"} ${isCur ? "cur" : ""}`}
                    onClick={() => {
                      if (local >= 0) void loadTrack(local);
                      else void loadRemoteTrack(plPreview.platform, plPreview.tracks, i);
                    }}
                    title={local >= 0 ? "点击播放本地文件" : "点击在线播放（无需本地文件）"}
                  >
                    <span className="track-no">{String(i + 1).padStart(2, "0")}</span>
                    <span className="track-name">{t.name}</span>
                    <span className="pl-artist">{t.artist}</span>
                    <span className="track-size">{fmt(t.duration_sec)}</span>
                    {local >= 0 ? (
                      <span className="pl-badge ok"><Check size={12} /> 本地</span>
                    ) : (
                      <span className="pl-badge onl"><Globe2 size={12} /> 在线</span>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        )}
        {savedPl.length > 0 && (
          <div className="pl-saved">
            {savedPl.map((p) => (
              <div key={p.id} className="pl-card">
                <div className="pl-head">
                  {p.cover ? (
                    <img className="pl-cover" src={p.cover} alt="" />
                  ) : (
                    <div className="pl-cover ph">♫</div>
                  )}
                  <div className="pl-meta">
                    <div className="pl-name">{p.name}</div>
                    <div className="pl-sub">
                      {p.platform === "qq" ? "QQ 音乐" : "网易云音乐"} · {p.tracks.length} 首 ·{" "}
                      {new Date(p.created_at * 1000).toLocaleDateString()}
                    </div>
                  </div>
                  <button className="ghost-button" onClick={() => setPlOpenId(plOpenId === p.id ? "" : p.id)}>
                    {plOpenId === p.id ? "收起" : "曲目"}
                  </button>
                  <button
                    className="track-rm show"
                    title="删除歌单"
                    onClick={() => void removePlaylist(p.id)}
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
                {plOpenId === p.id && (
                  <div className="pl-tracks">
                    {p.tracks.map((t, i) => {
                      const local = findLocalMatch(t.name);
                      const isCur = remote?.list === p.tracks && remote.index === i;
                      return (
                        <div
                          key={`${t.name}-${i}`}
                          className={`pl-row ${local >= 0 ? "hit" : "onl"} ${isCur ? "cur" : ""}`}
                          onClick={() => {
                            if (local >= 0) void loadTrack(local);
                            else void loadRemoteTrack(p.platform, p.tracks, i);
                          }}
                          title={local >= 0 ? "点击播放本地文件" : "点击在线播放（无需本地文件）"}
                        >
                          <span className="track-no">{String(i + 1).padStart(2, "0")}</span>
                          <span className="track-name">{t.name}</span>
                          <span className="pl-artist">{t.artist}</span>
                          <span className="track-size">{fmt(t.duration_sec)}</span>
                          {local >= 0 ? (
                            <span className="pl-badge ok"><Check size={12} /></span>
                          ) : (
                            <span className="pl-badge onl"><Globe2 size={12} /></span>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            ))}
          </div>
        )}
        <p className="security-note">
          歌单保存曲目元数据（歌名 / 歌手 / 时长 / 平台 id）到本机 <code>music/playlists.json</code>；支持网易云音乐与
          QQ 音乐分享链接（含短链）。点曲目即播放：有本地文件放本地，其余走平台在线试听（VIP / 无版权歌曲可能播不了；
          QQ 曲目失败时自动换网易云同名曲）。
        </p>
      </div>
    </div>
  );
}

function ChangelogPage({
  currentVersion,
  onNotice,
}: {
  currentVersion: string;
  onNotice: (message: string) => void;
}) {
  const [data, setData] = useState<Changelog | null>(null);
  const [showHistory, setShowHistory] = useState(false);

  useEffect(() => {
    api
      .changelog()
      .then(setData)
      .catch((error) => {
        setData(null);
        onNotice(String(error));
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const current = data?.entries.find((entry) => entry.current) ?? data?.entries[0];
  const history = data?.entries.filter((entry) => entry !== current) ?? [];

  const renderItems = (entry: ChangelogEntry) => {
    // 把 `path` 形式渲染成行内代码，保持更新日志里的路径可读。
    const renderText = (text: string) =>
      text.split(/(`[^`]+`)/g).map((part, index) =>
        part.startsWith("`") && part.endsWith("`") && part.length > 2 ? (
          <code key={index}>{part.slice(1, -1)}</code>
        ) : (
          <span key={index}>{part}</span>
        ),
      );

    return (
      <ul className="changelog-list">
        {entry.items.map((item, index) => {
          const lines = item.split("\n");
          const head = lines[0];
          const children = lines.slice(1).map((line) => line.replace(/^· /, ""));
          return (
            <li key={index}>
              {renderText(head)}
              {children.length > 0 && (
                <ul className="changelog-sub">
                  {children.map((child, childIndex) => (
                    <li key={childIndex}>{renderText(child)}</li>
                  ))}
                </ul>
              )}
            </li>
          );
        })}
      </ul>
    );
  };

  return (
    <div className="page-stack">
      <section className="section-heading">
        <div>
          <span className="eyebrow">RELEASE NOTES</span>
          <h3>{currentVersion ? `Aurora Launcher ${currentVersion}` : "更新内容"}</h3>
          <p className="section-subtitle">
            更新说明随版本内置在启动器中，与仓库里的 RELEASE_NOTES.md 一致。
          </p>
        </div>
      </section>

      {data === null ? (
        <div className="empty-state">
          <LoaderCircle className="spin" size={22} />
          <p>正在读取更新内容…</p>
        </div>
      ) : (
        <>
          {current && (
            <article className="changelog-card current">
              <header>
                <div>
                  <span className="pill accent mini">当前版本</span>
                  <h4>v{current.version}</h4>
                </div>
                <ScrollText size={18} />
              </header>
              {current.items.length ? renderItems(current) : <p className="security-note">该版本没有记录条目。</p>}
            </article>
          )}

          {history.length > 0 && (
            <section className="changelog-history">
              <button className="text-button" onClick={() => setShowHistory((value) => !value)}>
                <History size={15} />
                {showHistory ? "收起历史版本" : `查看历史版本（${history.length}）`}
                <ChevronRight size={15} className={showHistory ? "flip" : ""} />
              </button>
              {showHistory &&
                history.map((entry) => (
                  <article className="changelog-card" key={entry.version}>
                    <header>
                      <h4>v{entry.version}</h4>
                      {entry.history && <em>历史</em>}
                    </header>
                    {renderItems(entry)}
                  </article>
                ))}
            </section>
          )}
        </>
      )}
    </div>
  );
}

function CreateInstance({
  manifest,
  onClose,
  onNotice,
  onCreated,
}: {
  manifest: VersionManifest | null;
  onClose: () => void;
  onNotice: (message: string) => void;
  onCreated: (instance: Instance) => Promise<void>;
}) {
  const [name, setName] = useState("我的新世界");
  const [version, setVersion] = useState(manifest?.latest_release ?? "1.21.1");
  const [loader, setLoader] = useState<LoaderId>("vanilla");
  const [loaderVersion, setLoaderVersion] = useState("");
  const [loaderVersions, setLoaderVersions] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [installing, setInstalling] = useState(false);
  const installProgress = useLoaderProgress(installing);
  const releases = useMemo(
    () => (manifest?.versions ?? []).filter((item) => item.kind === "release").slice(0, 120),
    [manifest],
  );
  const staticLoader = ["labymod"].includes(loader);

  useEffect(() => {
    let cancelled = false;
    setLoaderVersions([]);
    setLoaderVersion("");
    if (loader === "vanilla") return;
    api
      .loaderVersions(loader, version)
      .then((catalog) => {
        if (!cancelled) setLoaderVersions(catalog.versions);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [loader, version]);

  const create = async () => {
    setBusy(true);
    try {
      const instance = await api.createInstance({
        name: name.trim(),
        minecraftVersion: version,
        loader,
        loaderVersion: loaderVersion.trim() || undefined,
      });
      await onCreated(instance);
      if (loader === "labymod") {
        void api
          .openExternal("https://www.labymod.net/en/download")
          .catch(() => undefined);
        onNotice(
          "实例已创建。LabyMod 4 是独立启动器，已打开官方下载页；安装时选择本实例的 game 目录。",
        );
        return;
      }
      if (loader !== "vanilla") {
        setInstalling(true);
        onNotice(`正在下载并安装 ${version} 的 ${loader}，请稍候…`);
        try {
          const result = await api.installLoader(
            instance.id,
            loader,
            loaderVersion.trim(),
          );
          await onCreated(instance);
          onNotice(`已安装 ${loader} ${loaderVersion.trim() || ""}，版本 ${result.version_id}`);
        } catch (installError) {
          onNotice(
            `实例已创建，但加载器安装失败：${String(installError)}。可在实例管理中重试。`,
          );
        } finally {
          setInstalling(false);
        }
      }
    } catch (error) {
      onNotice(String(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="modal-backdrop" onMouseDown={(event) => {
      if (event.target === event.currentTarget) onClose();
    }}>
      <div className="modal">
        <div className="modal-top">
          <span>新建游戏实例</span>
          <button className="icon-button" onClick={onClose}>
            <X size={17} />
          </button>
        </div>
        <div className="form-stack">
          <label className="field-label">
            实例名称
            <input value={name} onChange={(event) => setName(event.target.value)} />
          </label>
          <label className="field-label">
            Minecraft 版本
            {releases.length ? (
              <select value={version} onChange={(event) => setVersion(event.target.value)}>
                {releases.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.id}
                  </option>
                ))}
              </select>
            ) : (
              <input value={version} onChange={(event) => setVersion(event.target.value)} />
            )}
          </label>
          <label className="field-label">
            加载器
            <select value={loader} onChange={(event) => setLoader(event.target.value as LoaderId)}>
              {loaderEntries.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
          </label>
          {loader !== "vanilla" && (
            <label className="field-label">
              加载器版本
              {staticLoader || loaderVersions.length === 0 ? (
                <input
                  value={loaderVersion}
                  onChange={(event) => setLoaderVersion(event.target.value)}
                  placeholder="可留空，自动安装最新适配版"
                />
              ) : (
                <select
                  value={loaderVersion}
                  onChange={(event) => setLoaderVersion(event.target.value)}
                >
                  <option value="">稍后选择</option>
                  {loaderVersions.slice(0, 60).map((value) => (
                    <option key={value} value={value}>
                      {value}
                    </option>
                  ))}
                </select>
              )}
            </label>
          )}
          <p className="security-note">
            每个实例会创建独立的 game、mods、resourcepacks、shaderpacks、saves、datapacks、logs 与 downloads 目录。
          </p>
          {installing && installProgress && <LoaderProgressLine progress={installProgress} />}
          <div className="modal-actions">
            <button className="ghost-button" onClick={onClose}>
              取消
            </button>
            <button
              className="primary-button"
              onClick={() => void create()}
              disabled={busy || !name.trim() || !version.trim()}
            >
              {busy ? <LoaderCircle className="spin" size={17} /> : <Plus size={17} />} 创建实例
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

export default App;
