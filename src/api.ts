import { invoke } from "@tauri-apps/api/core";

// 交接给外部运行层只在安卓 WebView 里成立；桌面端仍走「导出整合包」+ 原生保存对话框。
export const isAndroid = typeof navigator !== "undefined" && /Android/i.test(navigator.userAgent);

export type Instance = {
  id: string;
  name: string;
  minecraft_version: string;
  loader: string;
  loader_version?: string | null;
  directory: string;
  state: string;
  java_path?: string | null;
  memory_mb: number;
  created_at: number;
  launch_version_id?: string | null;
};

export type LoaderInfo = { id: string; name: string; kind: string; support: string };
export type SearchResult = {
  source: string;
  precise?: boolean;
  id: string;
  name: string;
  description: string;
  icon_url?: string;
  downloads: number;
  url: string;
};
export type VersionManifest = {
  latest_release: string;
  latest_snapshot: string;
  versions: { id: string; kind: string; url: string; release_time: string }[];
};
export type ResourceFile = {
  filename: string;
  url: string;
  primary: boolean;
  size: number;
  hashes: Record<string, string>;
};
export type VersionDependency = {
  project_id: string;
  dependency_type: string;
};
export type ResourceVersion = {
  id: string;
  name: string;
  version_number: string;
  game_versions: string[];
  loaders: string[];
  files: ResourceFile[];
  dependencies?: VersionDependency[];
};
export type DependencyInfo = {
  project_id: string;
  slug: string;
  title: string;
  description: string;
  icon_url?: string;
};
export type CurseForgeFile = {
  id: number;
  mod_id: number;
  display_name: string;
  file_name: string;
  file_length: number;
  download_url?: string;
  release_type: string;
  game_versions: string[];
  mod_loader?: string;
  sha1?: string;
};

export type DiscoverItem = {
  source: string;
  id: string;
  slug: string;
  name: string;
  description: string;
  icon_url?: string | null;
  downloads: number;
  follows: number;
  updated: string;
  categories: string[];
  game_versions: string[];
  loaders: string[];
  url: string;
  kind: string;
  precise?: boolean;
};;

export type UpdateAsset = {
  name: string;
  url: string;
  size: number;
  sha256?: string | null;
  kind: string;
};
export type UpdateCheck = {
  current: string;
  latest: string;
  update_available: boolean;
  release_url: string;
  notes: string;
  assets: UpdateAsset[];
};
export type UpdateDownload = { path: string; sha256: string; size: number };
export type ClearCacheReport = {
  freed_bytes: number;
  cleared: number;
  failed: string[];
};
export type UpdateProgress = {
  filename: string;
  downloaded: number;
  total: number;
};

export type DiscoverPage = {
  items: DiscoverItem[];
  total: number;
  offset: number;
  limit: number;
  source: string;
  note?: string | null;
};

export type LoaderCatalog = {
  id: string;
  name: string;
  game_version: string;
  versions: string[];
  installer_url?: string | null;
  installer_template?: string | null;
  page: string;
  note: string;
};

export type AppSettings = {
  proxy: string;
  sakura_enabled: boolean;
  shared_game_dir: string;
  download_source: string;
  ms_client_id: string;
  active_account: string;
  mp_peers?: string;
  instances_dir?: string;
  data_dir?: string;
  sakura_source?: string;
  launch_pipeline?: string;
  jvm_optimize?: boolean;
  jvm_gc?: string;
  extra_jvm_args?: string;
  extra_game_args?: string;
  window_width?: number;
  window_height?: number;
  window_fullscreen?: boolean;
  ui_theme?: string;
  world_backup_enabled?: boolean;
  world_backup_keep?: number;
  world_backup_max_mb?: number;
  world_rollback_auto?: boolean;
  runtime_mode?: string;
};
export type ProxyTest = { ok: boolean; status: number; latency_ms: number; message: string };
export type SakuraBackground = { data_url: string; cached: boolean };
export type AccountView = {
  id: string;
  kind: string;
  name: string;
  uuid: string;
  active: boolean;
  server?: string;
};
export type DeviceCode = {
  device_code: string;
  user_code: string;
  verification_uri: string;
  verification_uri_complete?: string | null;
  expires_in: number;
  interval: number;
  message: string;
};
export type PollResult = {
  status: string;
  account?: AccountView | null;
  message: string;
  terminal: boolean;
  hint?: string | null;
};
export type ClientIdCheck = { ok: boolean; message: string };
export type YggdrasilProfile = { id: string; name: string };
export type YggdrasilLogin = {
  account?: AccountView | null;
  pending_id?: string | null;
  profiles: YggdrasilProfile[];
};
export type LittleSkinOauthDevice = {
  device_code: string;
  user_code: string;
  verification_uri: string;
  verification_uri_complete?: string | null;
  expires_in: number;
  interval: number;
};
export type MpStatus = {
  running: boolean;
  role: string;
  network_name: string;
  room_code: string;
  virtual_ip: string;
  peers_connected: number;
  log_tail: string[];
};
export type AiSettingsView = {
  enabled: boolean;
  base_url: string;
  model: string;
  key_set: boolean;
  name: string;
};
export type AiSettingsInput = {
  enabled: boolean;
  base_url: string;
  model: string;
  key?: string;
  name: string;
};
export type AiReply = { reply: string };
export type LoaderProgressPayload = {
  stage: string;
  filename: string;
  downloaded: number;
  total: number;
};
export type ResourceProgressPayload = {
  filename: string;
  downloaded: number;
  total: number;
};
export type LittleSkinOauthPoll = {
  status: string;
  terminal: boolean;
  message: string;
  account?: AccountView | null;
};
export type LoaderInstallResult = { version_id: string; installer: string; log: string };

export type ContentKind =
  | "mod"
  | "shader"
  | "resourcepack"
  | "datapack"
  | "save"
  | "screenshot"
  | "schematic"
  | "server";

export type ContentItem = {
  name: string;
  is_dir: boolean;
  size: number;
  modified: number;
  enabled?: boolean | null;
  level_name?: string | null;
  last_played?: number | null;
};

export type ContentSummary = {
  mod_count: number;
  shader_count: number;
  resourcepack_count: number;
  save_count: number;
  screenshot_count: number;
  schematic_count: number;
  server_count: number;
};

export type ModUpgradeDep = { project_id: string; title: string };

export type ModUpdateEntry = {
  names: string[];
  enabled: boolean;
  source: string;
  project_id: string;
  title: string;
  current_version: string;
  latest_version: string;
  latest_version_id: string;
  filename: string;
  size: number;
  downloadable: boolean;
  dependencies: ModUpgradeDep[];
};

export type ModUpdateReport = {
  updates: ModUpdateEntry[];
  up_to_date: number;
  not_found: string[];
  errors: string[];
};

export type ModUpgradeResult = {
  installed: string[];
  backup_dir?: string | null;
  warnings: string[];
};

export type ModBackupInfo = {
  id: string;
  created_at: number;
  legacy: boolean;
  rolled_back: boolean;
  old_files: string[];
  new_files: string[];
  added_dependencies: string[];
  total_bytes: number;
};

export type ModRollbackResult = {
  restored: string[];
  removed: string[];
  warnings: string[];
};

export type WorldSnapshot = {
  world: string;
  id: string;
  created_at: number;
  files: number;
  bytes: number;
  trigger: string;
};

export type WorldRestoreReport = {
  world: string;
  snapshot_id: string;
  snapshot_at: number;
  quarantined: string;
  files: number;
  reason: string;
};

export type WorldRollbackEvent = {
  instance_id: string;
  message: string;
  actions: { world: string; kind: string; detail: string }[];
  warnings: string[];
};

export type RuntimeInfo = {
  component: string;
  version: string;
  major: number;
  files: number;
  bytes: number;
  java: string;
  working: boolean;
};

export type RuntimeOverview = {
  os_key: string;
  supported: boolean;
  mode: string;
  root: string;
  total_bytes: number;
  installed: RuntimeInfo[];
  options: {
    component: string;
    label: string;
    major: number;
    installed: boolean;
    bytes: number;
    working: boolean;
  }[];
};

export type RuntimeProgressEvent = { component: string; line: string };

export type ServerEntry = {
  name: string;
  ip: string;
  hidden: boolean;
  icon_data_url?: string | null;
};

export type ServerInput = {
  name: string;
  ip: string;
  hidden: boolean;
  icon_base64?: string | null;
};

export type ConfigEntry = { path: string; size: number; modified: number };
export type ConfigFile = { path: string; content: string };

export type MusicTrack = { file: string; name: string; size: number };
export type MusicChunk = { data: string; offset: number; total: number };

export type LyricsResult = {
  lrc: string;
  /** embedded | lrclib | netease | none */
  source: string;
  /** 是否带时间戳（可随播放滚动） */
  synced: boolean;
};

export type PlaylistTrack = {
  name: string;
  artist: string;
  duration_sec: number;
  /** 平台曲目 id（netease 数字 id / qq songmid）；旧收藏歌单可能为空串 */
  id: string;
};
export type RemotePlaylist = {
  /** netease | qq */
  platform: string;
  name: string;
  cover: string;
  tracks: PlaylistTrack[];
};
export type SavedPlaylist = {
  id: string;
  platform: string;
  name: string;
  cover: string;
  source_url: string;
  created_at: number;
  tracks: PlaylistTrack[];
};

/** 在线试听流句柄：music_stream_chunk 分块取数据拼 Blob 播放 */
export type StreamMeta = { stream_id: string; mime: string; total: number };

export type ChangelogEntry = {
  version: string;
  current: boolean;
  history: boolean;
  items: string[];
};
export type Changelog = { version: string; entries: ChangelogEntry[] };

export type ModMeta = {
  title?: string | null;
  version?: string | null;
  mod_id?: string | null;
  loader?: string | null;
  description?: string | null;
};
export type ImportResult = {
  kind: string;
  name: string;
  files: number;
  overrides: number;
  loader?: string | null;
  loader_version?: string | null;
  minecraft?: string | null;
};
export type HandoffResult = {
  path: string;
  name: string;
  size: number;
  files: number;
  launched: boolean;
  message: string;
};
/* 安卓自带运行层：字段名与 src-tauri/src/android_runtime.rs 的 serde 输出保持一致。 */
export type AndroidRuntimeStatus = {
  android: boolean;
  abi: string;
  supported: boolean;
  installed: boolean;
  dir: string;
  javaVersion: string;
  bytes: number;
  files: number;
  message: string;
};
export type AndroidBootReport = {
  ok: boolean;
  abi: string;
  javaHome: string;
  dlopenDetail: string;
  createDetail: string;
  javaVersion: string;
  javaHomeProp: string;
  osArch: string;
  maxMemoryMib: number;
  /* 内存重新分配三份账，与 src-tauri/src/android_runtime.rs 的 BootReport 对齐。 */
  heapBudgetMib: number;
  nativeBudgetMib: number;
  reserveBudgetMib: number;
  processors: number;
  smokeDetail: string;
  message: string;
};
/* 本机运行条件探针：字段名与 src-tauri/src/device.rs 的 serde 输出保持一致。 */
export type DeviceProbe = {
  android: boolean;
  abi: string;
  bitness: number;
  apiLevel: number;
  model: string;
  gpuHint: string;
  ramTotalMib: number;
  cpuCores: number;
  selinux: string;
  execOk: boolean;
  execDetail: string;
  dlopenOk: boolean;
  dlopenDetail: string;
};
export type AppInfo = {
  name: string;
  version: string;
  data_dir: string;
  curseforge_configured: boolean;
  curseforge_mode: string;
  region_locked: boolean;
};

/* 安卓兼容体检：字段名与 src-tauri/src/compat.rs 的 serde 输出保持一致。 */
export type CompatNative = {
  path: string;
  size: number;
  format: string;
  arch: string;
  usable: boolean;
};
export type CompatReference = { class: string; symbols: string[] };
export type CompatMixin = {
  config: string;
  package: string;
  desktop_input: CompatReference[];
  client_count: number;
  server_count: number;
};
export type CompatReport = {
  file_name: string;
  size: number;
  loader: string;
  declared_versions: string[];
  signed: boolean;
  natives: CompatNative[];
  blocking_natives: CompatNative[];
  awt: CompatReference[];
  desktop_input: CompatReference[];
  mixins: CompatMixin[];
  verdict: "ready" | "rewritable" | "risky";
  actions: string[];
};
export type CompatOutcome = {
  file_name: string;
  verdict: "ready" | "rewritable" | "risky";
  changed: boolean;
  summary: {
    dropped_entries: string[];
    replaced_entries: string[];
    signature_stripped: boolean;
    record_added: boolean;
    output_size: number;
  } | null;
  backup: string | null;
  error: string | null;
};
/* 建议补装的性能/兼容模组（只给查询词，下载走现有 Modrinth 链路）。 */
export type CompatMod = { name: string; query: string; reason: string; license: string };
/* 模组自身配置的降级记录：只动 config/ 里已经存在的文件，改动前有备份。 */
export type ConfigAdjust = {
  file: string;
  applied: string[];
  skipped: string[];
  backup: string | null;
  error: string | null;
};

export const api = {
  info: () => invoke<AppInfo>("app_info"),
  checkForUpdate: () => invoke<UpdateCheck>("check_for_update"),
  downloadUpdate: (asset: UpdateAsset) =>
    invoke<UpdateDownload>("download_update", {
      name: asset.name,
      url: asset.url,
      size: asset.size,
      sha256: asset.sha256 ?? null,
    }),
  applyUpdate: (path: string) => invoke<void>("apply_update", { path }),
  applyPortableUpdate: (path: string) =>
    invoke<void>("apply_portable_update", { path }),
  openUpdateFolder: () => invoke<void>("open_update_folder"),
  clearGameCache: () => invoke<ClearCacheReport>("clear_game_cache"),
  instances: () => invoke<Instance[]>("list_instances"),
  loaders: () => invoke<LoaderInfo[]>("list_loaders"),
  java: () => invoke<{ path: string; version: string; vendor: string }[]>("detect_java"),
  versions: () => invoke<VersionManifest>("minecraft_manifest"),
  settings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) => invoke<void>("save_settings", { settings }),
  testProxy: (proxy: string) => invoke<ProxyTest>("test_proxy", { proxy }),
  sakura: (refresh = false) => invoke<SakuraBackground>("fetch_sakura_background", { refresh }),
  createInstance: (payload: {
    name: string;
    minecraftVersion: string;
    loader: string;
    loaderVersion?: string;
  }) => invoke<Instance>("create_instance", payload),
  updateInstance: (payload: {
    id: string;
    name?: string;
    loaderVersion?: string;
    javaPath?: string;
    memoryMb?: number;
  }) => invoke<Instance>("update_instance", payload),
  openInstance: (id: string) => invoke<void>("open_instance_folder", { id }),
  deleteInstance: (id: string) => invoke<void>("delete_instance", { id }),
  openExternal: (url: string) => invoke<void>("open_external", { url }),
  discover: (payload: {
    kind: string;
    source?: string;
    query?: string;
    gameVersion?: string;
    loader?: string;
    sort?: string;
    offset?: number;
    limit?: number;
  }) => invoke<DiscoverPage>("discover_resources", payload),
  modrinth: (query: string, projectType?: string, gameVersion?: string) =>
    invoke<SearchResult[]>("search_modrinth", { query, projectType, gameVersion }),
  curseforge: (query: string, gameVersion?: string, classId?: number) =>
    invoke<SearchResult[]>("search_curseforge", { query, gameVersion, classId }),
  curseforgeFiles: (modId: number, gameVersion?: string, modLoaderType?: number) =>
    invoke<CurseForgeFile[]>("curseforge_files", { modId, gameVersion, modLoaderType }),
  installCurseForgeFile: (payload: { instanceId: string; category: string; file: CurseForgeFile }) =>
    invoke<string>("install_curseforge_file", payload),
  downloadCurseForgeFile: (payload: { instanceId: string; file: CurseForgeFile }) =>
    invoke<string>("download_curseforge_file", payload),
  installModrinthFile: (payload: { instanceId: string; category: string; file: ResourceFile }) =>
    invoke<string>("install_modrinth_file", payload),
  downloadModrinthFile: (payload: { instanceId: string; file: ResourceFile }) =>
    invoke<string>("download_modrinth_file", payload),
  modrinthDependencySummaries: (ids: string[]) =>
    invoke<DependencyInfo[]>("modrinth_dependency_summaries", { ids }),
  modrinthVersions: (projectId: string, gameVersion?: string, loader?: string) =>
    invoke<ResourceVersion[]>("modrinth_versions", { projectId, gameVersion, loader }),
  loaderVersions: (id: string, gameVersion: string) =>
    invoke<LoaderCatalog>("loader_versions", { id, gameVersion }),
  downloadLoaderInstaller: (instanceId: string, url: string) =>
    invoke<string>("download_loader_installer", { instanceId, url }),
  setCurseForgeKey: (key: string) => invoke<void>("set_curseforge_key", { key }),
  clearCurseForgeKey: () => invoke<void>("clear_curseforge_key"),
  launchInstance: (instanceId: string) => invoke<string>("launch_instance", { instanceId }),
  killInstance: (instanceId: string) => invoke<void>("kill_instance", { instanceId }),
  launchStatus: (instanceId: string) => invoke<string>("get_launch_status", { instanceId }),
  instanceLog: (instanceId: string) => invoke<string[]>("get_instance_log", { instanceId }),
  installLoader: (instanceId: string, loader: string, version: string) =>
    invoke<LoaderInstallResult>("install_loader", { instanceId, loader, version }),
  importPack: (instanceId: string, path: string) =>
    invoke<ImportResult>("import_instance_pack", { instanceId, path }),
  importWorld: (instanceId: string, path: string) =>
    invoke<string>("import_instance_world", { instanceId, path }),
  exportPack: (instanceId: string, path: string) =>
    invoke<string>("export_instance_pack", { instanceId, path }),
  pickPackFile: () => invoke<string | null>("pick_pack_file"),
  pickWorldFile: () => invoke<string | null>("pick_world_file"),
  pickExportFile: (defaultName: string) => invoke<string | null>("pick_export_file", { defaultName }),
  handoffInstancePack: (instanceId: string) =>
    invoke<HandoffResult>("handoff_instance_pack", { instanceId }),
  handoffShareFile: (path: string) => invoke<HandoffResult>("handoff_share_file", { path }),
  deviceProbe: () => invoke<DeviceProbe>("device_probe"),
  androidRuntimeStatus: () => invoke<AndroidRuntimeStatus>("android_runtime_status"),
  androidRuntimeInstall: () => invoke<AndroidRuntimeStatus>("android_runtime_install"),
  androidRuntimeSelftest: () => invoke<AndroidBootReport>("android_runtime_selftest"),
  androidGlProbe: () => invoke<string>("android_gl_probe"),
  androidGlStatus: () => invoke<string>("android_gl_status"),
  pickFolder: () => invoke<string | null>("pick_folder"),
  pickJavaFile: () => invoke<string | null>("pick_java_file"),
  accounts: () => invoke<AccountView[]>("list_accounts"),
  addOfflineAccount: (name: string) => invoke<AccountView>("add_offline_account", { name }),
  setActiveAccount: (id: string) => invoke<void>("set_active_account", { id }),
  removeAccount: (id: string) => invoke<void>("remove_account", { id }),
  msStartLogin: () => invoke<DeviceCode>("ms_start_login"),
  msPollLogin: (deviceCode: string) => invoke<PollResult>("ms_poll_login", { deviceCode }),
  msCheckClientId: (clientId: string) => invoke<ClientIdCheck>("ms_check_client_id", { clientId }),
  yggdrasilLogin: (server: string, username: string, password: string) =>
    invoke<YggdrasilLogin>("yggdrasil_login", { server, username, password }),
  yggdrasilSelect: (pendingId: string, profileId: string) =>
    invoke<AccountView>("yggdrasil_select", { pendingId, profileId }),
  littleskinOauthStart: () => invoke<LittleSkinOauthDevice>("littleskin_oauth_start"),
  aiSettings: () => invoke<AiSettingsView>("ai_get_settings"),
  aiSaveSettings: (settings: AiSettingsInput) =>
    invoke<AiSettingsView>("ai_save_settings", { settings }),
  aiTestChat: (message: string) => invoke<AiReply>("ai_test_chat", { message }),
  aiInstallCompanion: (instanceId: string) =>
    invoke<string>("ai_install_companion", { instanceId }),
  mpHost: () => invoke<MpStatus>("mp_host"),
  mpJoin: (code: string) => invoke<MpStatus>("mp_join", { code }),
  mpStop: () => invoke<MpStatus>("mp_stop"),
  mpStatus: () => invoke<MpStatus>("mp_status"),
  littleskinOauthPoll: (deviceCode: string) =>
    invoke<LittleSkinOauthPoll>("littleskin_oauth_poll", { deviceCode }),
  contentSummary: (instanceId: string) =>
    invoke<ContentSummary>("instance_content_summary", { instanceId }),
  contentList: (instanceId: string, kind: ContentKind) =>
    invoke<ContentItem[]>("instance_content_list", { instanceId, kind }),
  contentDelete: (instanceId: string, kind: ContentKind, name: string) =>
    invoke<void>("instance_content_delete", { instanceId, kind, name }),
  contentOpenFolder: (instanceId: string, kind: ContentKind) =>
    invoke<void>("instance_content_open_folder", { instanceId, kind }),
  contentUpload: (instanceId: string, kind: ContentKind, source: string) =>
    invoke<string>("instance_content_upload", { instanceId, kind, source }),
  pickContentFile: (kind: ContentKind) => invoke<string | null>("pick_content_file", { kind }),
  modToggle: (instanceId: string, name: string, enable: boolean) =>
    invoke<void>("instance_mod_toggle", { instanceId, name, enable }),
  modToggleMany: (instanceId: string, names: string[], enable: boolean) =>
    invoke<number>("instance_mod_toggle_many", { instanceId, names, enable }),
  modMetadata: (instanceId: string) =>
    invoke<Record<string, ModMeta>>("instance_mod_metadata", { instanceId }),
  modUpdateCheck: (instanceId: string) =>
    invoke<ModUpdateReport>("instance_mod_update_check", { instanceId }),
  modUpgrade: (payload: {
    instanceId: string;
    names: string[];
    source: string;
    projectId: string;
    versionId: string;
    dependencyIds: string[];
  }) => invoke<ModUpgradeResult>("instance_mod_upgrade", payload),
  modBackups: (instanceId: string) =>
    invoke<ModBackupInfo[]>("instance_mod_backups", { instanceId }),
  modRollback: (instanceId: string, backupIds: string[]) =>
    invoke<ModRollbackResult>("instance_mod_rollback", { instanceId, backupIds }),
  compatScan: (instanceId: string) => invoke<CompatReport[]>("analyze_instance_compat", { instanceId }),
  compatApply: (instanceId: string, backup: boolean) =>
    invoke<CompatOutcome[]>("apply_instance_compat", { instanceId, backup }),
  compatSuggestions: (instanceId: string) =>
    invoke<CompatMod[]>("compat_suggestions", { instanceId }),
  compatDowngradeConfigs: (instanceId: string, overlay: "native" | "translated") =>
    invoke<ConfigAdjust[]>("downgrade_instance_configs", { instanceId, overlay }),
  worldBackups: (instanceId: string) =>
    invoke<WorldSnapshot[]>("instance_world_backups", { instanceId }),
  worldBackupNow: (instanceId: string, world: string) =>
    invoke<WorldSnapshot>("instance_world_backup_now", { instanceId, world }),
  worldRestore: (instanceId: string, world: string, backupId: string) =>
    invoke<WorldRestoreReport>("instance_world_restore", { instanceId, world, backupId }),
  worldRepair: (instanceId: string, world: string) =>
    invoke<string>("instance_world_repair", { instanceId, world }),
  worldBackupDelete: (instanceId: string, world: string, backupId: string) =>
    invoke<void>("instance_world_backup_delete", { instanceId, world, backupId }),
  runtimeStatus: () => invoke<RuntimeOverview>("runtime_status"),
  runtimeInstall: (component: string) =>
    invoke<RuntimeInfo>("runtime_install", { component }),
  runtimeRemove: (component: string) =>
    invoke<number>("runtime_remove", { component }),
  exportWorld: (instanceId: string, name: string, path: string) =>
    invoke<string>("instance_save_export", { instanceId, name, path }),
  pickSaveExport: (defaultName: string) =>
    invoke<string | null>("pick_save_export", { defaultName }),
  imagePreview: (instanceId: string, kind: ContentKind, name: string) =>
    invoke<string>("instance_image_preview", { instanceId, kind, name }),
  saveOpen: (instanceId: string, name: string) =>
    invoke<void>("instance_save_open", { instanceId, name }),
  serverList: (instanceId: string) => invoke<ServerEntry[]>("instance_server_list", { instanceId }),
  serverSet: (instanceId: string, servers: ServerInput[]) =>
    invoke<void>("instance_server_set", { instanceId, servers }),
  configList: (instanceId: string) => invoke<ConfigEntry[]>("instance_config_list", { instanceId }),
  configRead: (instanceId: string, path: string) =>
    invoke<ConfigFile>("instance_config_read", { instanceId, path }),
  configWrite: (instanceId: string, path: string, content: string) =>
    invoke<void>("instance_config_write", { instanceId, path, content }),
  changelog: () => invoke<Changelog>("app_changelog"),
  pickMusicFiles: () => invoke<string[]>("pick_music_files"),
  musicImport: (paths: string[]) => invoke<MusicTrack[]>("music_import", { paths }),
  musicList: () => invoke<MusicTrack[]>("music_list"),
  musicRead: (file: string, offset: number) =>
    invoke<MusicChunk>("music_read", { file, offset }),
  musicDelete: (file: string) => invoke<void>("music_delete", { file }),
  musicClear: () => invoke<number>("music_clear"),
  musicLyrics: (file: string, duration: number) =>
    invoke<LyricsResult>("music_lyrics", { file, duration }),
  playlistFetch: (url: string) => invoke<RemotePlaylist>("music_playlist_fetch", { url }),
  playlistSave: (playlist: RemotePlaylist, sourceUrl: string) =>
    invoke<SavedPlaylist>("music_playlist_save", { playlist, sourceUrl }),
  playlistsList: () => invoke<SavedPlaylist[]>("music_playlists_list"),
  playlistDelete: (id: string) => invoke<void>("music_playlist_delete", { id }),
  /* 其他平台歌单在线播放：解析平台试听流 → Rust 内存缓存 → 分块读回 */
  musicStreamOpen: (platform: string, id: string, name: string, artist: string, durationSec: number) =>
    invoke<StreamMeta>("music_stream_open", { platform, id, name, artist, durationSec }),
  musicStreamChunk: (streamId: string, offset: number) =>
    invoke<MusicChunk>("music_stream_chunk", { streamId, offset }),
  musicLyricsRemote: (platform: string, id: string, title: string, artist: string, duration: number) =>
    invoke<LyricsResult>("music_lyrics_remote", { platform, id, title, artist, duration }),
};
