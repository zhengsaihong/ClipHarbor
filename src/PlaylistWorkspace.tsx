import { useMemo, useState } from "react";
import { Clipboard, Download, Folder, Info, LoaderCircle, RotateCcw, Search, Square, X } from "lucide-react";
import type { Dispatch, SetStateAction } from "react";
import type {
  AppSettings,
  EntryState,
  OutputFormat,
  PlaylistEntry,
  PlaylistInfo,
  Quality,
  QueueFilter,
  TaskProgress,
} from "./types";
import "./playlist-workspace.css";

interface PlaylistWorkspaceProps {
  playlist: PlaylistInfo;
  url: string;
  setUrl: (value: string) => void;
  parsing: boolean;
  pasteLink: () => void | Promise<void>;
  parse: () => void | Promise<void>;
  format: OutputFormat;
  setFormat: (value: OutputFormat) => void;
  quality: Quality;
  setQuality: (value: Quality) => void;
  playlistSubtitle: string;
  setPlaylistSubtitle: (value: string) => void;
  settings: AppSettings;
  running: boolean;
  chooseDirectory: () => void | Promise<void>;
  selectedEntries: Set<string>;
  setSelectedEntries: Dispatch<SetStateAction<Set<string>>>;
  entryStates: Record<string, EntryState>;
  entryErrors: Record<string, string>;
  entryProgress: Record<string, TaskProgress>;
  entryKey: (entry: PlaylistEntry) => string;
  retryEntries: string[];
  runPlaylist: (entryIds?: string[]) => void | Promise<void>;
  cancelDownload: () => void | Promise<void>;
  cancelEntry: (key: string) => void | Promise<void>;
  returnHome: () => void | Promise<void>;
  phaseLabels: Record<TaskProgress["phase"], string>;
  batchCompleted: number;
  batchFailed: number;
  batchCancelled: number;
  activeEntries: PlaylistEntry[];
  batchKeys: string[];
  bytesText: (bytes?: number) => string;
  durationText: (seconds: number) => string;
}

const stateText: Record<EntryState, string> = {
  pending: "等待",
  downloading: "下载中",
  completed: "完成",
  failed: "失败",
  cancelled: "已取消",
};

const filters: Array<[QueueFilter, string]> = [
  ["all", "全部"],
  ["pending", "等待"],
  ["downloading", "下载中"],
  ["completed", "完成"],
  ["failed", "失败"],
];

const formats: Array<[OutputFormat, string]> = [
  ["mp4", "MP4"],
  ["mkv", "MKV"],
  ["mp3", "MP3"],
];

const qualities: Array<[Quality, string]> = [
  ["1080", "1080p"],
  ["2160", "4K"],
  ["best", "最高"],
];

export default function PlaylistWorkspace({
  playlist,
  url,
  setUrl,
  parsing,
  pasteLink,
  parse,
  format,
  setFormat,
  quality,
  setQuality,
  playlistSubtitle,
  setPlaylistSubtitle,
  settings,
  running,
  chooseDirectory,
  selectedEntries,
  setSelectedEntries,
  entryStates,
  entryErrors,
  entryProgress,
  entryKey,
  retryEntries,
  runPlaylist,
  cancelDownload,
  cancelEntry,
  returnHome,
  phaseLabels,
  batchCompleted,
  batchFailed,
  batchCancelled,
  activeEntries,
  batchKeys,
  bytesText,
  durationText,
}: PlaylistWorkspaceProps) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<QueueFilter>("all");
  const [contextMenu, setContextMenu] = useState<{
    x: number;
    y: number;
    entry: PlaylistEntry;
    key: string;
    state: EntryState;
  } | null>(null);
  const handledCount = batchCompleted + batchFailed + batchCancelled;
  const batchPercent = batchKeys.length ? Math.round((handledCount / batchKeys.length) * 100) : 0;
  const folderName = settings.outputDirectory.split(/[/\\]/).filter(Boolean).pop() || "选择目录";
  const availableCount = playlist.entries.filter((entry) => entry.available).length;

  const counts = useMemo(() => {
    const queued = new Set(batchKeys);
    const next: Record<QueueFilter, number> = { all: queued.size, pending: 0, downloading: 0, completed: 0, failed: 0, cancelled: 0 };
    for (const entry of playlist.entries) {
      const key = entryKey(entry);
      if (queued.has(key)) next[entryStates[key] || "pending"] += 1;
    }
    return next;
  }, [batchKeys, entryKey, entryStates, playlist.entries]);

  const visibleEntries = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return playlist.entries.filter((entry) => {
      const state = entryStates[entryKey(entry)] || "pending";
      if (filter !== "all" && (state !== filter || !batchKeys.includes(entryKey(entry)))) return false;
      if (!needle) return true;
      return entry.title.toLowerCase().includes(needle) || String(entry.index).includes(needle);
    });
  }, [batchKeys, entryKey, entryStates, filter, playlist.entries, query]);

  const selectAll = () => setSelectedEntries(new Set(playlist.entries.filter((entry) => entry.available).map(entryKey)));
  const clearSelection = () => setSelectedEntries(new Set());

  return (
    <section className="stage">
      <aside className="deck">
        <div className="deck-top">
          <p className="eyebrow">播放列表</p>
          <button className="deck-home" type="button" onClick={() => void returnHome()}>返回首页</button>
        </div>
        <div className="deck-scroll">
        <h1>{playlist.title}</h1>
        <p className="deck-meta">{playlist.channel} · {playlist.entries.length} 个条目</p>

        <div className="meters">
          <div><b>{selectedEntries.size}</b><span>已选</span></div>
          <div><b>{activeEntries.length}</b><span>进行中</span></div>
          <div><b>{batchPercent}%</b><span>批次</span></div>
        </div>
        {batchKeys.length > 0 && <div className="meter-track" aria-hidden="true"><i style={{ width: `${batchPercent}%` }} /></div>}

        <div className="deck-link">
          <input value={url} onChange={(event) => setUrl(event.target.value)} onKeyDown={(event) => event.key === "Enter" && void parse()} aria-label="当前 YouTube 链接" />
          {url && <button type="button" aria-label="清空链接" onClick={() => setUrl("")}><X size={14} /></button>}
        </div>
        <button className="deck-paste" type="button" onClick={() => void pasteLink()} disabled={parsing}>
          {parsing ? <LoaderCircle className="spin" size={15} /> : <Clipboard size={15} />}
          {parsing ? "正在解析" : url.trim() ? "直接解析" : "粘贴链接"}
        </button>

        <div className="deck-group">
          <span>格式</span>
          <div className="pills">
            {formats.map(([value, label]) => <button key={value} type="button" className={format === value ? "on" : ""} onClick={() => setFormat(value)}>{label}</button>)}
          </div>
        </div>
        <div className="deck-group">
          <span>画质</span>
          <div className="pills">
            {format === "mp3"
              ? <button type="button" className="on" disabled>音频</button>
              : qualities.map(([value, label]) => <button key={value} type="button" className={quality === value ? "on" : ""} onClick={() => setQuality(value)}>{label}</button>)}
          </div>
        </div>
        <label className="deck-group">
          <span>字幕</span>
          <select value={playlistSubtitle} onChange={(event) => setPlaylistSubtitle(event.target.value)}>
            <option value="none">不下载</option>
            <option value="best">优先人工字幕</option>
            <option value="zh">中文</option>
            <option value="en">英文</option>
          </select>
        </label>
        <button className="deck-path" type="button" onClick={() => void chooseDirectory()} title={settings.outputDirectory || "选择保存目录"}>
          <Folder size={15} />
          <span>{folderName}</span>
        </button>
        </div>

        <div className="deck-actions">
          <button className="deck-go" type="button" onClick={() => void runPlaylist()} disabled={!settings.outputDirectory || selectedEntries.size === 0}>
            <Download size={16} />加入队列 {selectedEntries.size}
          </button>
          {running && <button className="deck-go cancel" type="button" onClick={() => void cancelDownload()}><Square size={13} fill="currentColor" />全部取消</button>}
          {retryEntries.length > 0 && !running && <button className="deck-retry" type="button" onClick={() => void runPlaylist(retryEntries)}><RotateCcw size={14} />重试 {retryEntries.length} 项</button>}
        </div>
      </aside>

      <section className="library">
        <header className="library-head">
          <div className="library-title">
            <strong>队列</strong>
            <span>{availableCount} 个可下载</span>
          </div>
          <div className="filters" role="tablist" aria-label="按状态筛选">
            {filters.map(([value, label]) => (
              <button key={value} type="button" role="tab" aria-selected={filter === value} className={filter === value ? "on" : ""} onClick={() => setFilter(value)}>
                {label}<b>{value === "all" ? counts.all : counts[value]}</b>
              </button>
            ))}
          </div>
          <label className="library-search">
            <Search size={14} />
            <input value={query} onChange={(event) => setQuery(event.target.value)} placeholder="搜索标题或序号" aria-label="搜索任务" />
            {query && <button type="button" aria-label="清除搜索" onClick={() => setQuery("")}><X size={13} /></button>}
          </label>
          <div className="library-select">
            <button type="button" onClick={selectAll}>全选</button>
            <button type="button" onClick={clearSelection}>清空</button>
          </div>
        </header>

        {playlist.partial && <div className="library-note"><Info size={15} /><span>{playlist.interruptionMessage || `识别已停止，已保留 ${playlist.entries.length} 个项目，可直接下载。`}</span></div>}

        <div className="library-list">
          {visibleEntries.length === 0 && <div className="library-empty">没有匹配的条目</div>}
          {visibleEntries.map((entry) => {
            const key = entryKey(entry);
            const state = entryStates[key] || "pending";
            const progress = entryProgress[key];
            const percent = progress?.percent ?? 0;
            const transfer = progress?.phase === "downloading"
              ? [progress.speed, progress.downloadedBytes && bytesText(progress.downloadedBytes).replace("预计 ", ""), progress.eta && `剩余 ${progress.eta}`].filter(Boolean).join(" · ")
              : progress?.message || "正在准备…";
            return (
              <label
                className={`task ${state}`}
                key={`${entry.id}-${entry.index}`}
                onContextMenu={(event) => {
                  event.preventDefault();
                  setContextMenu({
                    x: event.clientX,
                    y: event.clientY,
                    entry,
                    key,
                    state,
                  });
                }}
              >
                <input type="checkbox" checked={selectedEntries.has(key)} disabled={!entry.available || state === "downloading"} onChange={(event) => setSelectedEntries((current) => { const next = new Set(current); if (event.target.checked) next.add(key); else next.delete(key); return next; })} />
                <span className="task-index">{String(entry.index).padStart(2, "0")}</span>
                <span className="task-art">{entry.thumbnail ? <img src={entry.thumbnail} alt="" /> : null}</span>
                <span className="task-copy">
                  <strong title={entry.title}>{entry.title}</strong>
                  <small>{entry.duration ? durationText(entry.duration) : "时长待读取"}</small>
                  {state === "downloading" && progress && (
                    <span className="task-progress">
                      <span>
                        <em>{phaseLabels[progress.phase]}</em>
                        <b>{progress.phase === "preparing" ? "" : `${Math.round(percent)}%`}</b>
                        <button className="task-stop" type="button" onClick={(event) => { event.preventDefault(); void cancelEntry(key); }}>停止</button>
                      </span>
                      <i className={progress.phase === "preparing" ? "indeterminate" : ""}><b style={progress.phase === "preparing" ? undefined : { width: `${percent}%` }} /></i>
                      <small>{transfer}</small>
                    </span>
                  )}
                  {entryErrors[key] && <small className="task-error" title={entryErrors[key]}>{entryErrors[key]}</small>}
                </span>
                <span className="task-status">{entry.available ? (state === "downloading" && progress?.phase === "downloading" ? `${Math.round(percent)}%` : stateText[state]) : "不可用"}</span>
                {(state === "pending") && batchKeys.includes(key) && (
                  <button className="task-cancel" type="button" aria-label={`取消 ${entry.title}`} onClick={(event) => { event.preventDefault(); void cancelEntry(key); }}>
                    <X size={13} />
                  </button>
                )}
              </label>
            );
          })}
        </div>
      </section>
      {contextMenu && (
        <div
          className="task-context-backdrop"
          role="presentation"
          onMouseDown={() => setContextMenu(null)}
          onContextMenu={(event) => {
            event.preventDefault();
            setContextMenu(null);
          }}
        >
          <div
            className="task-context-menu"
            role="menu"
            style={{
              left: `${Math.min(contextMenu.x, window.innerWidth - 200)}px`,
              top: `${Math.min(contextMenu.y, window.innerHeight - 170)}px`,
            }}
            onMouseDown={(event) => event.stopPropagation()}
          >
            {contextMenu.entry.available && (
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  const targetKey = contextMenu.key;
                  setContextMenu(null);
                  void runPlaylist([targetKey]);
                }}
              >
                {contextMenu.state === "failed" ? "重试下载" : "立即加入下载"}
              </button>
            )}
            {(contextMenu.state === "downloading" ||
              (contextMenu.state === "pending" && batchKeys.includes(contextMenu.key))) && (
              <button
                type="button"
                role="menuitem"
                className="danger"
                onClick={() => {
                  const targetKey = contextMenu.key;
                  setContextMenu(null);
                  void cancelEntry(targetKey);
                }}
              >
                {contextMenu.state === "downloading" ? "停止下载" : "移出队列"}
              </button>
            )}
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                const targetUrl = contextMenu.entry.url;
                setContextMenu(null);
                if (targetUrl && navigator.clipboard?.writeText) {
                  void navigator.clipboard.writeText(targetUrl).catch(() => undefined);
                }
              }}
            >
              复制视频链接
            </button>
          </div>
        </div>
      )}
    </section>
  );
}
