import {
  Folder,
  Gauge,
  HardDrive,
  Info,
  LoaderCircle,
  LockKeyhole,
  RotateCcw,
  Settings,
  ShieldCheck,
  SlidersHorizontal,
  Subtitles,
  UserRound,
  X,
} from "lucide-react";
import type { Dispatch, SetStateAction } from "react";
import type {
  AppSettings,
  EnvironmentInfo,
  OutputFormat,
  Quality,
  YtDlpUpdateStatus,
} from "./types";
import { SettingsSelect, SettingsToggle } from "./settingsControls";

type SettingsTab = "general" | "downloads" | "account" | "media" | "about";

interface SettingsModalProps {
  open: boolean;
  onClose: () => void;
  tab: SettingsTab;
  setTab: Dispatch<SetStateAction<SettingsTab>>;
  settings: AppSettings;
  setSettings: Dispatch<SetStateAction<AppSettings>>;
  maxConcurrentDownloads: number;
  environment: EnvironmentInfo | null;
  updateStatus: YtDlpUpdateStatus | null;
  checkingUpdate: boolean;
  onChooseDirectory: () => void | Promise<void>;
  onCheckUpdate: () => void | Promise<void>;
  onOpenBuiltInLogin: () => void | Promise<void>;
  onSyncFormat: (format: OutputFormat) => void;
  onSyncQuality: (quality: Quality) => void;
  onSyncSubtitle: (subtitle: AppSettings["preferredSubtitle"]) => void;
}

const tabLabels: Record<SettingsTab, string> = {
  general: "通用",
  downloads: "下载与目录",
  account: "账号与登录",
  media: "字幕与媒体",
  about: "组件与更新",
};

export default function SettingsModal({
  open,
  onClose,
  tab,
  setTab,
  settings,
  setSettings,
  maxConcurrentDownloads,
  environment,
  updateStatus,
  checkingUpdate,
  onChooseDirectory,
  onCheckUpdate,
  onOpenBuiltInLogin,
  onSyncFormat,
  onSyncQuality,
  onSyncSubtitle,
}: SettingsModalProps) {
  if (!open) return null;

  return (
    <div
      className="modal-backdrop"
      role="presentation"
      onMouseDown={(event) => event.target === event.currentTarget && onClose()}
    >
      <section className="settings-window" role="dialog" aria-modal="true" aria-label="系统设置">
        <aside className="settings-sidebar">
          <div className="settings-identity">
            <Settings size={19} />
            <div>
              <strong>系统设置</strong>
            </div>
          </div>
          {(
            [
              ["general", SlidersHorizontal, "通用"],
              ["downloads", HardDrive, "下载与目录"],
              ["account", UserRound, "账号与登录"],
              ["media", Subtitles, "字幕与媒体"],
              ["about", Info, "组件与更新"],
            ] as const
          ).map(([key, Icon, label]) => (
            <button
              key={key}
              className={tab === key ? "active" : ""}
              type="button"
              onClick={() => setTab(key)}
            >
              <Icon size={17} />
              <span>{label}</span>
            </button>
          ))}
        </aside>
        <div className="settings-content">
          <header>
            <div>
              <h2>{tabLabels[tab]}</h2>
              <p>修改会自动保存</p>
            </div>
            <button className="icon-button" type="button" aria-label="关闭设置" onClick={onClose}>
              <X size={18} />
            </button>
          </header>
          {tab === "general" && (
            <div className="settings-sections">
              <SettingsSelect
                label="界面外观"
                hint="跟随系统会自动适配浅色或深色"
                value={settings.theme}
                onChange={(value) =>
                  setSettings((current) => ({
                    ...current,
                    theme: value as AppSettings["theme"],
                  }))
                }
                options={[
                  ["system", "跟随系统"],
                  ["light", "浅色"],
                  ["dark", "深色"],
                ]}
              />
              <SettingsToggle
                label="关闭窗口后保留在菜单栏"
                hint="下载不会中断，菜单栏显示总体百分比"
                checked={settings.closeToTray}
                onChange={(checked) =>
                  setSettings((current) => ({ ...current, closeToTray: checked }))
                }
              />
            </div>
          )}
          {tab === "downloads" && (
            <div className="settings-sections">
              <label className="settings-row concurrency-setting">
                <div className="concurrency-heading">
                  <strong>同时下载</strong>
                  <span>{settings.concurrentDownloads} 项</span>
                </div>
                <input
                  type="range"
                  min={1}
                  max={maxConcurrentDownloads}
                  step={1}
                  value={settings.concurrentDownloads}
                  aria-label="同时下载"
                  aria-describedby="concurrency-help"
                  aria-valuetext={`${settings.concurrentDownloads} 项`}
                  onChange={(event) =>
                    setSettings((current) => ({
                      ...current,
                      concurrentDownloads: event.target.valueAsNumber,
                    }))
                  }
                />
                <div className="concurrency-scale" aria-hidden="true">
                  {Array.from({ length: maxConcurrentDownloads }, (_, index) => (
                    <span key={index}>{index + 1}</span>
                  ))}
                </div>
                <span id="concurrency-help">默认 3 项，从下一批开始生效。</span>
              </label>
              <div className="settings-row stacked">
                <div>
                  <strong>默认下载目录</strong>
                  <span>{settings.outputDirectory}</span>
                </div>
                <button
                  className="settings-action"
                  type="button"
                  onClick={() => void onChooseDirectory()}
                >
                  <Folder size={14} />
                  选择目录
                </button>
              </div>
              <SettingsSelect
                label="默认格式"
                hint="新解析的任务默认使用此格式"
                value={settings.defaultFormat}
                onChange={(value) => {
                  const next = value as OutputFormat;
                  setSettings((current) => ({ ...current, defaultFormat: next }));
                  onSyncFormat(next);
                }}
                options={[
                  ["mp4", "MP4 · 兼容"],
                  ["mkv", "MKV · 原画"],
                  ["mp3", "MP3 · 音频"],
                ]}
              />
              <SettingsSelect
                label="默认画质"
                hint="MP4 在必要时仍会转换为 H.264"
                value={settings.defaultQuality}
                onChange={(value) => {
                  const next = value as Quality;
                  setSettings((current) => ({ ...current, defaultQuality: next }));
                  onSyncQuality(next);
                }}
                options={[
                  ["1080", "1080p"],
                  ["2160", "4K (2160p)"],
                  ["best", "最高画质"],
                ]}
              />
              <div className="settings-row">
                <div>
                  <strong>单任务速度限制</strong>
                  <span>设为 0 表示不限速，单位 KB/s</span>
                </div>
                <div className="number-setting">
                  <Gauge size={14} />
                  <input
                    type="number"
                    min="0"
                    step="100"
                    value={settings.speedLimitKbps}
                    onChange={(event) =>
                      setSettings((current) => ({
                        ...current,
                        speedLimitKbps: Math.max(0, Number(event.target.value) || 0),
                      }))
                    }
                  />
                  <em>KB/s</em>
                </div>
              </div>
              <SettingsToggle
                label="为播放列表创建同名文件夹"
                hint="关闭后直接保存到默认下载目录"
                checked={settings.createPlaylistFolder}
                onChange={(checked) =>
                  setSettings((current) => ({ ...current, createPlaylistFolder: checked }))
                }
              />
              <SettingsToggle
                label="播放列表文件名前添加序号"
                hint="例如 01 - 视频标题.mp4"
                checked={settings.autoNumberPlaylist}
                onChange={(checked) =>
                  setSettings((current) => ({ ...current, autoNumberPlaylist: checked }))
                }
              />
            </div>
          )}
          {tab === "account" && (
            <div className="settings-sections">
              <SettingsSelect
                label="读取浏览器登录状态"
                hint="ClipHarbor 不读取你的 Google 密码"
                value={settings.browser || ""}
                onChange={(value) =>
                  setSettings((current) => ({ ...current, browser: value || null }))
                }
                options={[
                  ["", "自动使用内置登录或公开视频"],
                  ...(environment?.browsers || []).map(
                    (browser) => [browser, browser] as [string, string],
                  ),
                ]}
              />
              <div className="settings-row stacked">
                <div>
                  <strong>内置 YouTube 登录</strong>
                  <span>
                    {environment?.embeddedLogin
                      ? "已保存在本机，Cookie 不会上传。会话失效时再重新登录即可"
                      : "在隔离的 YouTube 官方窗口中登录，Cookie 仅保存在本机"}
                  </span>
                </div>
                <button
                  className="settings-action"
                  type="button"
                  onClick={() => {
                    onClose();
                    void onOpenBuiltInLogin();
                  }}
                >
                  <LockKeyhole size={14} />
                  {environment?.embeddedLogin ? "重新登录" : "登录 YouTube"}
                </button>
              </div>
            </div>
          )}
          {tab === "media" && (
            <div className="settings-sections">
              <SettingsSelect
                label="播放列表默认字幕"
                hint="单视频仍可在下载前选择具体字幕"
                value={settings.preferredSubtitle}
                onChange={(value) => {
                  const next = value as AppSettings["preferredSubtitle"];
                  setSettings((current) => ({ ...current, preferredSubtitle: next }));
                  onSyncSubtitle(next);
                }}
                options={[
                  ["none", "不下载"],
                  ["best", "优先人工字幕"],
                  ["zh", "中文"],
                  ["en", "英文"],
                ]}
              />
              <div className="settings-note">
                <ShieldCheck size={17} />
                <span>
                  <b>兼容 MP4 规则始终启用</b>：MP4 最终使用 H.264 + AAC；如果源视频只有
                  VP9/AV1，会保持分辨率并自动转码。
                </span>
              </div>
            </div>
          )}
          {tab === "about" && (
            <div className="settings-sections">
              <div className="dependency-status">
                <span className={environment?.ytDlpAvailable ? "ok" : "missing"}>
                  {environment?.ytDlpAvailable ? "✓" : "!"} yt-dlp{" "}
                  {environment?.ytDlpVersion || "未找到"}
                </span>
                <span
                  className={
                    environment?.ffmpegAvailable && environment?.ffprobeAvailable ? "ok" : "missing"
                  }
                >
                  {environment?.ffmpegAvailable ? "✓" : "!"} FFmpeg{" "}
                  {environment?.ffmpegVersion || "未找到"}
                </span>
              </div>
              <div className="settings-row stacked">
                <div>
                  <strong>yt-dlp 更新</strong>
                  <span>
                    {updateStatus?.message || "使用本地版本，每 7 天最多检查一次 GitHub 更新。"}
                  </span>
                </div>
                <button
                  className="settings-action"
                  type="button"
                  onClick={() => void onCheckUpdate()}
                  disabled={checkingUpdate}
                >
                  {checkingUpdate ? (
                    <LoaderCircle className="spin" size={13} />
                  ) : (
                    <RotateCcw size={13} />
                  )}
                  {checkingUpdate ? "检查中" : "立即检查"}
                </button>
              </div>
            </div>
          )}
        </div>
      </section>
    </div>
  );
}
