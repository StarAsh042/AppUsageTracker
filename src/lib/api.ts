import { invoke } from '@tauri-apps/api/core';
import { get } from 'svelte/store';
import { lang as langStore } from './i18n';

export interface AppIdentity {
  app_key: string;
  process_name: string;
  display_name: string;
  exe_path: string;
}

export interface CategoryRule {
  name: string;
  keywords: string[];
}

export interface WidgetPrefs {
  always_on_top: boolean;
  locked: boolean;
  edge_snap: boolean;
  compact: boolean;
  opacity: number;
  accent: string;
}

export interface WindowGeometry {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface WindowPrefs {
  main: WindowGeometry;
  widget: WindowGeometry;
}

export interface AppDetail {
  app_key: string;
  display_name: string;
  exe_path: string;
  category: string;
  total_seconds: number;
  daily: { date: string; seconds: number }[];
}

export interface ScannedApp {
  app_key: string;
  display_name: string;
  category: string;
  source: string;
}

export type CategoryNature = 'productive' | 'neutral' | 'distracting';

export interface TrackerSettings {
  idle_threshold_seconds: number;
  foreground_poll_ms: number;
  start_with_windows: boolean;
  excluded_app_keys: string[];
  data_directory: string;
  theme: string;
  rest_reminder_minutes: number;
  retention_days: number;
  backup_keep: number;
  backup_redact_sensitive?: boolean;
  show_floating_widget: boolean;
  category_daily_limit_minutes: Record<string, number>;
  app_category_overrides: Record<string, string>;
  category_rules: CategoryRule[];
  daily_goal_minutes: number;
  hotkeys_enabled: boolean;
  hotkey_main: string;
  hotkey_widget: string;
  api_enabled: boolean;
  api_port: number;
  category_nature: Record<string, string>;
  app_display_names: Record<string, string>;
  record_window_titles: boolean;
  record_web: boolean;
  web_heartbeat_interval_secs: number;
  title_exclude_patterns: string[];
  language: string;
  update_check_mode: string;
  update_daily_hour: number;
  update_last_working_method: string;
  update_last_check_date: string;
  ignored_update_version: string;
  schema_version: number;
  widget: WidgetPrefs;
  window: WindowPrefs;
}

export interface LiveTopApp {
  display_name: string;
  category: string;
  active_seconds: number;
}

export interface LiveStatus {
  state: string;
  current_app: AppIdentity | null;
  current_category: string | null;
  current_seconds: number;
  today_total_seconds: number;
  top_apps: LiveTopApp[];
}

export interface DashboardApp {
  app_key: string;
  display_name: string;
  process_name: string;
  exe_path: string;
  icon_data_url: string | null;
  zh_name: string | null;
  category: string;
  active_seconds: number;
  percent: number;
}

export interface DashboardCategory {
  name: string;
  seconds: number;
  percent: number;
}

export interface DashboardTrendPoint {
  date: string;
  seconds: number;
  score: number | null;
}

export interface DashboardData {
  from: string;
  to: string;
  total_active_seconds: number;
  top_app: string | null;
  apps: DashboardApp[];
  categories: DashboardCategory[];
  trend: DashboardTrendPoint[];
}

// 日历 / 对比页专用：后端已按日期、应用、分类聚合，不含图标、中文名与评分
export interface DailyTotal {
  date: string;
  seconds: number;
}

export interface AppTotal {
  app_key: string;
  display_name: string;
  category: string;
  active_seconds: number;
}

export interface CategoryTotal {
  name: string;
  seconds: number;
}

export interface LightweightStats {
  from: string;
  to: string;
  total_active_seconds: number;
  trend: DailyTotal[];
  apps: AppTotal[];
  categories: CategoryTotal[];
}

export interface TimelineSegment {
  app_key: string;
  display_name: string;
  category: string;
  start_time: string;
  end_time: string;
  duration_seconds: number;
}

export interface TimelineState {
  state: string;
  start_time: string;
  end_time: string;
  duration_seconds: number;
}

export interface TimelineData {
  date: string;
  segments: TimelineSegment[];
  states: TimelineState[];
}

export interface ExtInstallResult {
  browser: string;
  name: string;
  ok: boolean;
  /** ok / not_found / pack_failed / bad_crx / registry_failed */
  code: string;
  extension_id: string;
  message: string;
}

export const api = {
  getLiveStatus: () => invoke<LiveStatus>('get_live_status'),
  getDashboard: (from: string, to: string) => invoke<DashboardData>('get_dashboard', { from, to }),
  getLightweightStats: (from: string, to: string) => invoke<LightweightStats>('get_lightweight_stats', { from, to }),
  getTimeline: (date: string) => invoke<TimelineData>('get_timeline', { date }),
  getAppDetail: (appKey: string, from: string, to: string) => invoke<AppDetail>('get_app_detail', { appKey, from, to }),
  scanInstalledApps: () => invoke<ScannedApp[]>('scan_installed_apps'),
  getSettings: () => invoke<TrackerSettings>('get_settings'),
  saveSettings: (settings: TrackerSettings) => invoke<void>('save_settings', { settings }),
  setPaused: (paused: boolean) => invoke<void>('set_paused', { paused }),
  setAppCategory: (appKey: string, category: string) => invoke<void>('set_app_category', { appKey, category }),
  saveCategoryRules: (rules: CategoryRule[]) => invoke<void>('save_category_rules', { rules }),
  exportCsv: (from: string, to: string) => invoke<string>('export_csv', { from, to }),
  exportWeeklyReport: () => invoke<string>('export_weekly_report'),
  dbMaintenance: () => invoke<DbMaintenance>('db_maintenance'),
  getExtensionPath: () => invoke<string>('get_extension_path'),
  openBrowserExtPage: (browser: string) => invoke<void>('open_browser_ext_page', { browser }),
  clearAllData: () => invoke<void>('clear_all_data'),
  listCategories: () => invoke<string[]>('list_available_categories'),
  openPath: (path: string) => invoke<void>('open_path', { path }),
  getVersion: () => invoke<string>('get_app_version'),
  showWidgetMenu: () => invoke<void>('show_widget_menu'),
  setWidgetCollapsed: (collapsed: boolean) => invoke<void>('set_widget_collapsed', { collapsed }),
  toggleMainWindow: () => invoke<void>('toggle_main_window'),
  toggleWidget: () => invoke<boolean>('toggle_widget'),
  closeWidget: () => invoke<void>('close_widget'),
  smartInstallExtension: () => invoke<ExtInstallResult[]>('smart_install_extension'),
  excludeApp: (appKey: string) => invoke<void>('exclude_app', { appKey }),
  setAppDisplayName: (appKey: string, name: string) => invoke<void>('set_app_display_name', { appKey, name }),
  getTopTitles: (from: string, to: string, limit: number) => invoke<TopTitle[]>('get_top_titles', { from, to, limit }),
  getTopWeb: (from: string, to: string, limit: number) => invoke<TopWeb[]>('get_top_web', { from, to, limit }),
  checkUpdate: () => invoke<UpdateInfo | null>('check_update'),
  startUpdateDownload: () => invoke<void>('start_update_download'),
  installDownloadedUpdate: (version: string) => invoke<void>('install_downloaded_update', { version }),
  updateWidgetSettings: (widget: WidgetPrefs) => invoke<void>('update_widget_settings', { widget }),
  exportBackupJson: () => invoke<string>('export_backup_json'),
  importBackupJson: () => invoke<string>('import_backup_json'),
  listBackups: () => invoke<string[]>('list_backups'),
  deleteBackup: (name: string) => invoke<void>('delete_backup', { name }),
  openBackupDir: () => invoke<void>('open_backup_dir'),
  restoreBackupNamed: (name: string) => invoke<string>('restore_backup_named', { name }),
  restoreBackupContent: (content: string) => invoke<string>('restore_backup_content', { content }),
};

export interface TopWeb {
  domain: string;
  title: string;
  seconds: number;
}

export interface TopTitle {
  app_key: string;
  display_name: string;
  category: string;
  title: string;
  seconds: number;
}

export interface DbMaintenance {
  integrity: string;
  vacuum_ok: boolean;
  page_count: number;
  freelist: number;
  page_size: number;
  checkpoint_ok: boolean;
  db_bytes: number;
}

export interface UpdateInfo {
  version: string;
  notes: string;
  date: string;
}

export type UpdateStage = 'downloading' | 'ready' | 'error';

export interface UpdateProgress {
  stage: UpdateStage;
  version: string;
  downloaded: number;
  total: number | null;
  percent: number;
  message: string | null;
}

export const CATEGORY_PALETTE = [
  '#4f8cff',
  '#3ecf8e',
  '#f5a623',
  '#a78bfa',
  '#22d3ee',
  '#fb923c',
  '#f472b6',
  '#94a3b8',
];

export const WIDGET_ACCENTS: Record<string, string> = {
  blue: '#4f8cff',
  cyan: '#22d3ee',
  violet: '#a78bfa',
  green: '#34d399',
  orange: '#fb923c',
  pink: '#f472b6',
};

export const UNCATEGORIZED = '未分类';

export function fmtDuration(sec: number): string {
  const t = Math.floor(sec);
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const s = t % 60;
  if (get(langStore) === 'en') {
    if (h > 0) return `${h}h${m}m`;
    if (m > 0) return `${m}m${s}s`;
    return `${s}s`;
  }
  if (h > 0) return `${h}小时${m}分`;
  if (m > 0) return `${m}分${s}秒`;
  return `${s}秒`;
}

/**
 * 分类名的英文映射。只覆盖系统内置的分类：tracker-core 默认规则里的八个分类名
 * 与 UNCATEGORIZED。用户自建的同名分类会被一起翻译，这是可接受的取舍 ——
 * 分类名是数据不是文案，不能走 t() 字典。
 */
const CATEGORY_EN: Record<string, string> = {
  [UNCATEGORIZED]: 'Uncategorized',
  开发: 'Development',
  浏览器: 'Browser',
  办公: 'Office',
  沟通: 'Communication',
  设计: 'Design',
  娱乐: 'Entertainment',
  工具: 'Tools',
  系统: 'System',
};

const mapCat = (name: string) => CATEGORY_EN[name] ?? name;

export function categoryLabel(cat: string, lang: 'zh' | 'en' = 'zh'): string {
  if (lang !== 'en') return cat;
  // 分类支持「父/子」层级写法（Dashboard 的 catTree 按 '/' 拆），只翻父级：
  // 顶层可能是内置分类名，子级一定是用户自己写的。
  const cut = cat.indexOf('/');
  return cut < 0 ? mapCat(cat) : mapCat(cat.slice(0, cut).trim()) + cat.slice(cut);
}

export function stateLabel(state: string, lang: 'zh' | 'en' = 'zh'): string {
  if (lang === 'en') {
    const en: Record<string, string> = {
      Active: 'Tracking',
      Idle: 'Idle',
      Locked: 'Locked',
      Suspended: 'Suspended',
      Paused: 'Paused',
    };
    return en[state] ?? state;
  }
  const map: Record<string, string> = {
    Active: '统计中',
    Idle: '空闲',
    Locked: '已锁定',
    Suspended: '系统挂起',
    Paused: '已暂停',
  };
  return map[state] ?? state;
}

// 实现放在 ./compare（纯逻辑、可单测），这里保持原有导入路径不变
export { localDateKey } from './compare';
