import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  CheckCircle2,
  ChevronDown,
  Clipboard,
  Download,
  ExternalLink,
  FileVideo2,
  Folder,
  Info,
  ListVideo,
  LoaderCircle,
  LockKeyhole,
  RotateCcw,
  Settings,
  ShieldCheck,
  Square,
  X,
} from "lucide-react";
import type {
  AppSettings,
  DownloadRequest,
  EntryState,
  EnvironmentInfo,
  OutputFormat,
  ParseResult,
  ParseProgress,
  PendingLink,
  PlaylistInfo,
  PlaylistEntry,
  Quality,
  SourceChoice,
  SubtitleOption,
  TaskProgress,
  VideoInfo,
  YtDlpUpdateStatus,
} from "./types";
import PlaylistWorkspace from "./PlaylistWorkspace";
import SettingsModal from "./SettingsModal";

const maxConcurrentDownloads = 8;

function entryKey(entry: { id: string; index: number }) {
  return `${entry.index}:${entry.id}`;
}

function sourceChoiceFor(rawUrl: string): SourceChoice | null {
  try {
    const parsed = new URL(rawUrl);
    const listId = parsed.searchParams.get("list");
    const videoId = parsed.searchParams.get("v") || (parsed.hostname === "youtu.be" ? parsed.pathname.split("/").filter(Boolean)[0] : null);
    if (listId && videoId) {
      return {
        title: "这个链接同时包含视频和播放列表",
        description: "请选择本次要添加到下载列表的内容。",
        options: [
          { label: "只下载这个视频", description: "仅添加当前正在观看的视频", url: `https://www.youtube.com/watch?v=${videoId}` },
          { label: "下载整个播放列表", description: "读取列表条目后可继续全选或单选", url: `https://www.youtube.com/playlist?list=${listId}` },
        ],
      };
    }
    const path = parsed.pathname.replace(/\/$/, "");
    const isChannel = path.startsWith("/@") || path.startsWith("/channel/") || path.startsWith("/c/") || path.startsWith("/user/");
    if (isChannel && !/[\/](videos|shorts|streams)$/.test(path)) {
      return {
        title: "这是一个 YouTube 频道",
        description: "频道内容很多，请选择要读取的栏目。",
        options: [
          { label: "频道全部视频", description: "读取频道的视频栏目", url: `${parsed.origin}${path}/videos` },
          { label: "频道 Shorts", description: "只读取竖屏短视频", url: `${parsed.origin}${path}/shorts` },
          { label: "频道直播回放", description: "只读取直播与回放", url: `${parsed.origin}${path}/streams` },
        ],
      };
    }
  } catch { return null; }
  return null;
}

const defaultSettings: AppSettings = {
  outputDirectory: "",
  browser: null,
  defaultFormat: "mp4",
  defaultQuality: "1080",
  theme: "system",
  closeToTray: true,
  concurrentDownloads: 3,
  speedLimitKbps: 0,
  preferredSubtitle: "none",
  createPlaylistFolder: true,
  autoNumberPlaylist: true,
};

const phaseLabels: Record<TaskProgress["phase"], string> = {
  preparing: "正在准备…",
  downloading: "正在下载…",
  subtitle: "正在处理字幕…",
  merging: "正在合并音视频…",
  transcoding: "正在转换为兼容 H.264…",
  verifying: "正在校验文件…",
  completed: "下载完成",
  failed: "下载失败",
  cancelled: "已取消",
};

function durationText(seconds: number) {
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const rest = Math.floor(seconds % 60);
  return hours > 0
    ? `${hours}:${String(minutes).padStart(2, "0")}:${String(rest).padStart(2, "0")}`
    : `${minutes}:${String(rest).padStart(2, "0")}`;
}

function bytesText(bytes?: number) {
  if (!bytes || bytes <= 0) return "大小待解析";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `预计 ${value >= 10 ? value.toFixed(0) : value.toFixed(1)} ${units[unit]}`;
}

function App() {
  const [url, setUrl] = useState("");
  const [video, setVideo] = useState<VideoInfo | null>(null);
  const [playlist, setPlaylist] = useState<PlaylistInfo | null>(null);
  const [selectedEntries, setSelectedEntries] = useState<Set<string>>(new Set());
  const [entryStates, setEntryStates] = useState<Record<string, EntryState>>({});
  const [entryErrors, setEntryErrors] = useState<Record<string, string>>({});
  const [playlistSubtitle, setPlaylistSubtitle] = useState("none");
  const [batchKeys, setBatchKeys] = useState<string[]>([]);
  const [entryProgress, setEntryProgress] = useState<Record<string, TaskProgress>>({});
  const playlistTasks = useRef(new Map<string, string>());
  const entryActiveTasks = useRef(new Map<string, string>());
  const singleTask = useRef<string | null>(null);
  const queueAbort = useRef(new Set<string>());
  const queueStop = useRef(false);
  const queuePending = useRef<PlaylistEntry[]>([]);
  const queueWorkers = useRef(0);
  const queuePump = useRef<(() => void) | null>(null);
  const [parsing, setParsing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [format, setFormat] = useState<OutputFormat>("mp4");
  const [quality, setQuality] = useState<Quality>("1080");
  const [subtitleKey, setSubtitleKey] = useState("none");
  const [settings, setSettings] = useState<AppSettings>(defaultSettings);
  const [environment, setEnvironment] = useState<EnvironmentInfo | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [progress, setProgress] = useState<TaskProgress | null>(null);
  const [running, setRunning] = useState(false);
  const [updateStatus, setUpdateStatus] = useState<YtDlpUpdateStatus | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [phaseStartedAt, setPhaseStartedAt] = useState(Date.now());
  const [elapsedSeconds, setElapsedSeconds] = useState(0);
  const [sourceChoice, setSourceChoice] = useState<SourceChoice | null>(null);
  const [loginPrompt, setLoginPrompt] = useState(false);
  const [loginChecking, setLoginChecking] = useState(false);
  const [pendingLinks, setPendingLinks] = useState<PendingLink[]>([]);
  const [settingsTab, setSettingsTab] = useState<"general" | "downloads" | "account" | "media" | "about">("general");
  const [parseProgress, setParseProgress] = useState<ParseProgress | null>(null);

  useEffect(() => {
    const saved = localStorage.getItem("clipharbor-settings");
    if (saved) {
      try {
        const restored = { ...defaultSettings, ...JSON.parse(saved) } as AppSettings;
        if (!Number.isInteger(restored.concurrentDownloads) || restored.concurrentDownloads < 1 || restored.concurrentDownloads > maxConcurrentDownloads) {
          restored.concurrentDownloads = defaultSettings.concurrentDownloads;
        }
        setSettings(restored);
        setFormat(restored.defaultFormat);
        setQuality(restored.defaultQuality);
        setPlaylistSubtitle(restored.preferredSubtitle);
      } catch {
        localStorage.removeItem("clipharbor-settings");
      }
    }

    invoke<EnvironmentInfo>("get_environment")
      .then((info) => {
        setEnvironment(info);
        setSettings((current) => ({
          ...current,
          outputDirectory: current.outputDirectory || info.outputDirectory,
        }));
      })
      .catch((reason) => setError(String(reason)));

    invoke<YtDlpUpdateStatus>("check_ytdlp_update", { force: false })
      .then(setUpdateStatus)
      .catch(() => undefined);

    const unlisten = listen<TaskProgress>("task-progress", (event) => {
      const update = event.payload;
      const key = playlistTasks.current.get(update.taskId);
      if (key) {
        setEntryProgress((current) => ({ ...current, [key]: update }));
      } else if (singleTask.current === update.taskId) {
        setProgress(update);
      }
    });
    const unlistenParse = listen<ParseProgress>("parse-progress", (event) => {
      setParseProgress(event.payload);
    });
    return () => {
      void unlisten.then((stop) => stop());
      void unlistenParse.then((stop) => stop());
    };
  }, []);

  useEffect(() => {
    if (settings.outputDirectory) {
      localStorage.setItem("clipharbor-settings", JSON.stringify(settings));
    }
  }, [settings]);

  useEffect(() => {
    const unlisten = listen("youtube-login-finish-requested", () => { void finishBuiltInLogin(); });
    const unlistenTrayCancel = listen("tray-cancel-all-requested", () => { void cancelDownload(); });
    return () => {
      void unlisten.then((stop) => stop());
      void unlistenTrayCancel.then((stop) => stop());
    };
  }, [url, settings.browser]);

  useEffect(() => {
    document.documentElement.dataset.theme = settings.theme;
    void invoke("set_close_to_tray", { enabled: settings.closeToTray });
  }, [settings.closeToTray, settings.theme]);

  useEffect(() => {
    setPhaseStartedAt(Date.now());
    setElapsedSeconds(0);
  }, [progress?.taskId, progress?.phase]);

  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => {
      setElapsedSeconds(Math.max(0, Math.floor((Date.now() - phaseStartedAt) / 1000)));
    }, 1000);
    return () => window.clearInterval(timer);
  }, [phaseStartedAt, running]);

  const batchCompleted = batchKeys.filter((key) => entryStates[key] === "completed").length;
  const batchFailed = batchKeys.filter((key) => entryStates[key] === "failed").length;
  const batchCancelled = batchKeys.filter((key) => entryStates[key] === "cancelled").length;
  const activeEntries = playlist?.entries.filter((entry) => entryStates[entryKey(entry)] === "downloading") ?? [];
  const retryEntries = playlist?.entries.filter((entry) => entryStates[entryKey(entry)] === "failed").map(entryKey) ?? [];
  const batchPending = batchKeys.length - batchCompleted - batchFailed - batchCancelled - activeEntries.length;
  const batchPercent = batchKeys.length
    ? Math.round(100 * (batchCompleted + batchFailed + batchCancelled) / batchKeys.length)
    : 0;

  useEffect(() => {
    const overall = playlist ? batchPercent : Math.round(progress?.percent ?? 0);
    void invoke("update_tray_progress", { percent: running ? overall : null, running });
  }, [playlist, progress?.percent, batchPercent, running]);

  useEffect(() => {
    if (running || parsing || sourceChoice || loginPrompt || pendingLinks.length === 0) return;
    if (!batchKeys.length && (!progress || !["completed", "failed", "cancelled"].includes(progress.phase))) return;
    const [next] = pendingLinks;
    setPendingLinks((current) => current.slice(1));
    setUrl(next.url);
    window.setTimeout(() => void parse(next.url), 0);
  }, [batchKeys.length, loginPrompt, parsing, pendingLinks, progress?.phase, running, sourceChoice]);

  const selectedSubtitle = useMemo<SubtitleOption | undefined>(() => {
    if (!video || subtitleKey === "none") return undefined;
    return video.subtitles.find(
      (item) => `${item.language}:${item.automatic ? "auto" : "manual"}` === subtitleKey,
    );
  }, [subtitleKey, video]);

  const selectedHeight = useMemo(() => {
    if (!video || video.availableHeights.length === 0) return 0;
    const maximum = Math.max(...video.availableHeights);
    if (quality === "best") return maximum;
    const target = Number(quality);
    const atOrBelow = video.availableHeights.filter((height) => height <= target);
    return atOrBelow.length ? Math.max(...atOrBelow) : Math.min(...video.availableHeights);
  }, [quality, video]);

  const needsTranscode = Boolean(
    video && format === "mp4" && selectedHeight && !video.h264Heights.includes(selectedHeight),
  );

  const estimatedSize = useMemo(() => {
    if (!video) return undefined;
    if (format === "mp3") return video.estimatedSizes.audio;
    return video.estimatedSizes[String(selectedHeight)];
  }, [format, selectedHeight, video]);

  async function parse(target = url, choiceResolved = false) {
    const cleaned = target.trim();
    if (!cleaned || running) return;
    if (!choiceResolved) {
      const choice = sourceChoiceFor(cleaned);
      if (choice) {
        setSourceChoice(choice);
        return;
      }
    }
    setParsing(true);
    setLoginPrompt(false);
    const parseId = crypto.randomUUID();
    setParseProgress({ parseId, phase: "connecting", sourceKind: /youtube\.com\/(?:@|channel\/|c\/|user\/)/.test(cleaned) ? "channel" : /[?&]list=/.test(cleaned) ? "playlist" : "video", foundCount: 0, message: "正在分析链接类型并连接 YouTube…" });
    setError(null);
    setProgress(null);
    setBatchKeys([]);
    setEntryProgress({});
    try {
      const result = await invoke<ParseResult>("parse_media", {
        request: { url: cleaned, browser: settings.browser, parseId },
      });
      if (result.kind === "video") {
        setVideo(result.data);
        setPlaylist(null);
      } else {
        setPlaylist(result.data);
        setVideo(null);
        setSelectedEntries(new Set(result.data.entries.filter((item) => item.available).map(entryKey)));
        setEntryStates(Object.fromEntries(result.data.entries.map((item) => [entryKey(item), "pending"])));
        setEntryErrors({});
      }
      setSubtitleKey("none");
    } catch (reason) {
      setVideo(null);
      setPlaylist(null);
      const message = String(reason);
      setError(message);
      if (/需要登录|要求登录|登录后访问|登录状态已失效|账号没有访问权限|not a bot|验证登录/.test(message)) {
        setLoginPrompt(true);
      }
    } finally {
      setParsing(false);
    }
  }

  async function pasteLink() {
    setError(null);
    const existing = url.trim();
    if (existing) {
      if (running) {
        setPendingLinks((current) =>
          current.some((item) => item.url === existing)
            ? current
            : [...current, { id: crypto.randomUUID(), url: existing }],
        );
      } else {
        await parse(existing);
      }
      return;
    }
    try {
      const text = (await navigator.clipboard.readText()).trim();
      if (!text) {
        document.querySelector<HTMLInputElement>("#video-url")?.focus();
        return;
      }
      setUrl(text);
      if (running) {
        setPendingLinks((current) =>
          current.some((item) => item.url === text)
            ? current
            : [...current, { id: crypto.randomUUID(), url: text }],
        );
      } else {
        await parse(text);
      }
    } catch {
      document.querySelector<HTMLInputElement>("#video-url")?.focus();
    }
  }

  async function chooseDirectory() {
    const selected = await open({
      directory: true,
      multiple: false,
      defaultPath: settings.outputDirectory || undefined,
      title: "选择下载文件夹",
    });
    if (typeof selected === "string") {
      setSettings((current) => ({ ...current, outputDirectory: selected }));
    }
  }

  async function checkUpdate() {
    setCheckingUpdate(true);
    try {
      const status = await invoke<YtDlpUpdateStatus>("check_ytdlp_update", { force: true });
      setUpdateStatus(status);
      const info = await invoke<EnvironmentInfo>("get_environment");
      setEnvironment(info);
    } catch (reason) {
      setUpdateStatus({ updateAvailable: false, updated: false, message: String(reason) });
    } finally {
      setCheckingUpdate(false);
    }
  }

  async function openBuiltInLogin() {
    setError(null);
    try {
      await invoke("open_youtube_login", { targetUrl: url || "https://www.youtube.com/" });
    } catch (reason) { setError(String(reason)); }
  }

  async function finishBuiltInLogin() {
    setLoginChecking(true);
    try {
      await invoke<number>("finish_youtube_login");
      setLoginPrompt(false);
      setError(null);
      setEnvironment((current) => current && { ...current, embeddedLogin: true });
      await parse(url, true);
    } catch (reason) { setError(String(reason)); }
    finally { setLoginChecking(false); }
  }

  async function startDownload() {
    if (!video || running || !settings.outputDirectory) return;
    const taskId = crypto.randomUUID();
    singleTask.current = taskId;
    const request: DownloadRequest = {
      taskId,
      url: url.trim(),
      title: video.title,
      outputDirectory: settings.outputDirectory,
      outputFormat: format,
      quality,
      subtitle: selectedSubtitle,
      browser: settings.browser || undefined,
      availableHeights: video.availableHeights,
      h264Heights: video.h264Heights,
      duration: video.duration,
      estimatedBytes: estimatedSize,
      supportsHttpFragments: video.supportsHttpFragments,
      speedLimitKbps: settings.speedLimitKbps || undefined,
    };
    setError(null);
    setRunning(true);
    setProgress({ taskId, phase: "preparing", percent: 0, message: "正在准备下载…" });
    try {
      await invoke("start_download", { request });
    } catch (reason) {
      setRunning(false);
      const message = String(reason);
      if (message !== "下载已取消。") {
        setError(message);
      }
    } finally {
      setRunning(false);
    }
  }

  function subtitleForPlaylist(info: { subtitles: SubtitleOption[] }) {
    if (playlistSubtitle === "none") return undefined;
    if (playlistSubtitle === "best") return info.subtitles.find((item) => !item.automatic) || info.subtitles[0];
    return info.subtitles.find((item) => item.language.toLowerCase().startsWith(playlistSubtitle));
  }

  async function runPlaylist(entryIds?: string[]) {
    if (!playlist || !settings.outputDirectory) return;
    const wanted = new Set(entryIds || [...selectedEntries]);
    const entries = playlist.entries.filter((entry) => {
      const key = entryKey(entry);
      const state = entryStates[key] || "pending";
      return wanted.has(key) && entry.available && state !== "downloading" && state !== "completed";
    });
    const indexWidth = String(playlist.entries.length).length;
    if (!entries.length) return;
    if (running) {
      // A batch is already draining the shared queue. Hand the new entries to
      // it and start another worker when every current one is busy, so nothing
      // sits waiting with nobody left to pick it up.
      queueStop.current = false;
      queuePending.current.push(...entries);
      setBatchKeys((current) => [...new Set([...current, ...entries.map(entryKey)])]);
      setEntryStates((current) => ({ ...current, ...Object.fromEntries(entries.map((entry) => [entryKey(entry), "pending" as const])) }));
      if (queueWorkers.current < settings.concurrentDownloads) queuePump.current?.();
      return;
    }
    // A new batch is a fresh decision, so an earlier "cancel all" must not
    // keep discarding everything added afterwards.
    queueStop.current = false;
    setError(null);
    setRunning(true);
    try {
      const playlistDirectory = settings.createPlaylistFolder
        ? await invoke<string>("prepare_playlist_directory", {
            baseDirectory: settings.outputDirectory,
            title: playlist.title,
          })
        : settings.outputDirectory;

      setBatchKeys((current) => [...new Set([...current, ...entries.map(entryKey)])]);
      setEntryErrors((current) => Object.fromEntries(Object.entries(current).filter(([key]) => !wanted.has(key))));
      setEntryStates((current) => ({ ...current, ...Object.fromEntries(entries.map((entry) => [entryKey(entry), "pending" as const])) }));
      queuePending.current.push(...entries);

      async function downloadNext() {
        queueWorkers.current += 1;
        try {
          while (!queueStop.current) {
            const entry = queuePending.current.shift();
            if (!entry) return;
          const key = entryKey(entry);
          if (queueAbort.current.has(key)) {
            queueAbort.current.delete(key);
            setEntryStates((current) => ({ ...current, [key]: "cancelled" }));
            continue;
          }
          const taskId = crypto.randomUUID();
          entryActiveTasks.current.set(key, taskId);
          setEntryStates((current) => ({ ...current, [key]: "downloading" }));
          setEntryProgress((current) => ({
            ...current,
            [key]: { taskId, phase: "preparing", percent: 0, message: "正在读取画质和字幕…" },
          }));

          try {
            // A flat listing has no format data, so each chosen entry still
            // needs one metadata pass. It now runs only for entries the user
            // actually selected, and only as many at once as the queue allows.
            let info: VideoInfo;
            try {
              info = await invoke<VideoInfo>("parse_video", {
                request: { url: entry.url, browser: settings.browser, taskId },
              });
            } catch (parseReason) {
              const message = String(parseReason);
              const canFallback =
                !queueAbort.current.has(key) &&
                !queueStop.current &&
                /登录|cookie|cookies|权限|受限|验证/i.test(message);
              if (!canFallback) throw parseReason;
              info = await invoke<VideoInfo>("parse_video", {
                request: {
                  url: entry.url,
                  browser: null,
                  skipAuth: !environment?.embeddedLogin,
                  taskId,
                },
              });
            }
            if (queueAbort.current.has(key) || queueStop.current) {
              queueAbort.current.delete(key);
              setEntryStates((current) => ({ ...current, [key]: "cancelled" }));
              continue;
            }
            const target = quality === "best" ? Infinity : Number(quality);
            const heights = info.availableHeights.length ? info.availableHeights : entry.availableHeights;
            const usable = heights.filter((height) => height <= target);
            const selected = usable.length ? Math.max(...usable) : Math.min(...heights);
            const request: DownloadRequest = {
              taskId, url: entry.url, title: info.title || entry.title, outputDirectory: playlistDirectory,
              outputFormat: format, quality, subtitle: subtitleForPlaylist(info), browser: settings.browser || undefined,
              availableHeights: heights, h264Heights: info.h264Heights, duration: info.duration || entry.duration,
              estimatedBytes: format === "mp3" ? info.estimatedSizes.audio : info.estimatedSizes[String(selected)],
              supportsHttpFragments: info.supportsHttpFragments,
              filenamePrefix: settings.autoNumberPlaylist ? `${String(entry.index).padStart(indexWidth, "0")} - ` : undefined,
              speedLimitKbps: settings.speedLimitKbps || undefined,
            };
            playlistTasks.current.set(taskId, key);
            await invoke("start_download", { request });
            setEntryStates((current) => ({ ...current, [key]: queueAbort.current.has(key) ? "cancelled" : "completed" }));
          } catch (reason) {
            if (queueAbort.current.has(key) || queueStop.current) {
              setEntryStates((current) => ({ ...current, [key]: "cancelled" }));
            } else {
              setEntryErrors((current) => ({ ...current, [key]: String(reason) }));
              setEntryStates((current) => ({ ...current, [key]: "failed" }));
            }
          } finally {
            queueAbort.current.delete(key);
            playlistTasks.current.delete(taskId);
            if (entryActiveTasks.current.get(key) === taskId) {
              entryActiveTasks.current.delete(key);
            }
          }
          }
        } finally {
          queueWorkers.current -= 1;
        }
      }

      queuePump.current = () => { if (queueWorkers.current < settings.concurrentDownloads) void downloadNext(); };
      const workerCount = Math.min(settings.concurrentDownloads, entries.length);
      await Promise.all(Array.from({ length: workerCount }, downloadNext));
      queuePump.current = null;
    } catch (reason) {
      setError(String(reason));
    } finally {
      setRunning(false);
    }
  }

  async function cancelEntry(key: string) {
    queueAbort.current.add(key);
    setEntryStates((current) =>
      current[key] === "downloading" ? { ...current, [key]: "cancelled" } : current,
    );
    const taskId =
      entryActiveTasks.current.get(key) ||
      [...playlistTasks.current.entries()].find(([, entryKey]) => entryKey === key)?.[0];
    if (taskId) await invoke("cancel_download", { taskId }).catch(() => undefined);
  }

  async function cancelDownload() {
    if (!running) return;
    const confirmed = await ask("未完成的临时文件会被清理。确定取消全部下载吗？", {
      title: "取消全部下载",
      kind: "warning",
      okLabel: "全部取消",
      cancelLabel: "继续下载",
    });
    if (!confirmed) return;
    if (playlist) {
      queueStop.current = true;
      queuePending.current = [];
      const taskIds = new Set<string>([
        ...playlistTasks.current.keys(),
        ...entryActiveTasks.current.values(),
      ]);
      await Promise.allSettled([...taskIds].map((taskId) => invoke("cancel_download", { taskId })));
    } else if (singleTask.current) {
      await invoke("cancel_download", { taskId: singleTask.current }).catch(() => undefined);
    }
  }

  function reset() {
    setVideo(null);
    setPlaylist(null);
    setProgress(null);
    setError(null);
    setUrl("");
    setSelectedEntries(new Set());
    setEntryStates({});
    setEntryErrors({});
    setEntryProgress({});
    setBatchKeys([]);
    setParseProgress(null);
    setPendingLinks([]);
    setSourceChoice(null);
    setLoginPrompt(false);
  }

  async function returnHome() {
    if (running) {
      const confirmed = await ask("列表还在下载。回到首页会取消未完成的任务，并清理临时文件。", {
        title: "回到首页",
        kind: "warning",
        okLabel: "取消并返回",
        cancelLabel: "留在这里",
      });
      if (!confirmed) return;
      queueStop.current = true;
      queuePending.current = [];
      const taskIds = [...playlistTasks.current.keys()];
      if (singleTask.current) taskIds.push(singleTask.current);
      await Promise.allSettled(taskIds.map((taskId) => invoke("cancel_download", { taskId })));
      setRunning(false);
    }
    reset();
  }

  const completed = !playlist && progress?.phase === "completed";
  const finalOutputPath = progress?.outputPath;
  const elapsedText = elapsedSeconds < 60
    ? `${elapsedSeconds} 秒`
    : `${Math.floor(elapsedSeconds / 60)} 分 ${elapsedSeconds % 60} 秒`;
  const progressDetailText = progress?.phase === "preparing"
    ? `正在解析画质、字幕和媒体地址 · 已等待 ${elapsedText}（这一阶段还没有下载速度）`
    : progress?.phase === "downloading"
      ? `${progress.downloadedBytes ? `已下载 ${bytesText(progress.downloadedBytes).replace("预计 ", "")}` : "正在接收媒体数据"}${progress.totalBytes ? ` / ${bytesText(progress.totalBytes).replace("预计 ", "")}` : ""}`
      : progress?.message || "正在处理媒体文件";

  return (
    <div className="app-shell">
      <header className="titlebar" data-tauri-drag-region onMouseDown={(event) => {
        const target = event.target as HTMLElement;
        if (event.button === 0 && !target.closest("button")) void getCurrentWindow().startDragging();
      }} onDoubleClick={(event) => {
        const target = event.target as HTMLElement;
        if (!target.closest("button")) void getCurrentWindow().toggleMaximize();
      }}>
        <div className="brand" data-tauri-drag-region>
          <span className="brand-mark"><Download size={15} strokeWidth={2.5} /></span>
          <span>ClipHarbor</span>
        </div>
        <button className="icon-button" type="button" onClick={() => setSettingsOpen(true)} aria-label="设置">
          <Settings size={18} />
        </button>
      </header>

      <main className={playlist ? "content workspace-host" : "content"}>
        {!playlist && !completed && <section className="intro">
          <p className="eyebrow">新的下载</p>
          <h1>把链接放在这里</h1>
          <p>视频、Shorts 或播放列表。先解析，再选择格式和画质。</p>
        </section>}
        {completed && <section className="intro">
          <p className="eyebrow">已保存</p>
          <h1>下载完成</h1>
          <p>文件已经放进你选择的目录。</p>
        </section>}

        {!playlist && !completed && (
          <div className="link-row">
            <div className="link-field">
              <ExternalLink size={17} />
              <input
                id="video-url"
                value={url}
                onChange={(event) => setUrl(event.target.value)}
                onPaste={(event) => {
                  const text = event.clipboardData.getData("text");
                  if (text.trim()) {
                    event.preventDefault();
                    setUrl(text.trim());
                    if (running) {
                      setPendingLinks((current) => current.some((item) => item.url === text.trim()) ? current : [...current, { id: crypto.randomUUID(), url: text.trim() }]);
                    } else {
                      window.setTimeout(() => void parse(text.trim()), 0);
                    }
                  }
                }}
                onKeyDown={(event) => event.key === "Enter" && void parse()}
                placeholder="YouTube 视频或播放列表链接"
                aria-label="YouTube 视频链接"
              />
              {url && (
                <button type="button" aria-label="清空链接" onClick={() => { setUrl(""); if (!running) { setVideo(null); setPlaylist(null); setError(null); } }}>
                  <X size={15} />
                </button>
              )}
            </div>
            <button className="primary paste-button" type="button" onClick={() => void pasteLink()} disabled={parsing}>
              {parsing ? <LoaderCircle className="spin" size={17} /> : <Clipboard size={17} />}
              {parsing ? "解析中" : running ? "加入列表" : url.trim() ? "直接解析" : "粘贴并解析"}
            </button>
          </div>
        )}

        {pendingLinks.length > 0 && (
          <section className="pending-sources">
            <header><div><strong>等待处理的链接</strong><span>{pendingLinks.length} 项</span></div><small>{running ? "当前任务完成后可继续解析" : "点击一项继续设置并下载"}</small></header>
            {pendingLinks.map((item) => <div className="pending-source-row" key={item.id}><ListVideo size={15} /><span title={item.url}>{item.url}</span><button type="button" disabled={running} onClick={() => { setPendingLinks((current) => current.filter((link) => link.id !== item.id)); setUrl(item.url); void parse(item.url); }}>{running ? "等待" : "解析"}</button><button className="remove-pending" type="button" aria-label="移除" onClick={() => setPendingLinks((current) => current.filter((link) => link.id !== item.id))}><X size={13} /></button></div>)}
          </section>
        )}

        {error && (
          <div className="error-banner" role="alert">
            <span>{error}</span>
            <div className="error-actions">
              {loginPrompt && <button type="button" onClick={() => void openBuiltInLogin()}><LockKeyhole size={14} />登录 YouTube</button>}
              {url && !running && <button type="button" onClick={() => void parse()}><RotateCcw size={14} />重试</button>}
            </div>
          </div>
        )}

        {!video && !playlist && !parsing && !completed && (
          <section className="empty-state">
            <strong>还没有任务</strong>
            <span>支持单视频、播放列表、1080p、4K，字幕可以另存为 SRT。</span>
            {settings.browser && <small><LockKeyhole size={12} />将使用 {settings.browser} 的 YouTube 登录状态</small>}
          </section>
        )}

        {parsing && parseProgress && (
          <section className="parse-status" aria-live="polite">
            <div className="parse-status-head"><div className="parse-status-icon"><LoaderCircle className="spin" size={20} /></div><div><strong>{parseProgress.sourceKind === "channel" ? "正在识别频道" : parseProgress.sourceKind === "playlist" ? "正在识别播放列表" : "正在识别视频"}</strong><span>{parseProgress.message}</span></div><b>{parseProgress.totalCount ? `${parseProgress.foundCount}/${parseProgress.totalCount}` : `${parseProgress.foundCount} 项`}</b></div>
            <div className={`progress-track ${parseProgress.totalCount ? "" : "indeterminate"}`}><div style={parseProgress.totalCount ? { width: `${Math.min(100, parseProgress.foundCount / parseProgress.totalCount * 100)}%` } : undefined} /></div>
            <div className="parse-stages"><span className="done">✓ 分析链接</span><span className={parseProgress.phase !== "connecting" ? "done" : "active"}>{parseProgress.phase !== "connecting" ? "✓" : "•"} 连接频道</span><span className={parseProgress.phase === "enumerating" || parseProgress.phase === "completed" ? "active" : ""}>• 读取视频条目</span></div>
            {parseProgress.latestTitle && <div className="parse-latest"><small>最近识别</small><strong title={parseProgress.latestTitle}>{parseProgress.latestTitle}</strong></div>}
          </section>
        )}

        {playlist && !completed && (
          <PlaylistWorkspace
            playlist={playlist}
            url={url}
            setUrl={setUrl}
            parsing={parsing}
            pasteLink={pasteLink}
            parse={parse}
            format={format}
            setFormat={setFormat}
            quality={quality}
            setQuality={setQuality}
            playlistSubtitle={playlistSubtitle}
            setPlaylistSubtitle={setPlaylistSubtitle}
            settings={settings}
            running={running}
            chooseDirectory={chooseDirectory}
            selectedEntries={selectedEntries}
            setSelectedEntries={setSelectedEntries}
            entryStates={entryStates}
            entryErrors={entryErrors}
            entryProgress={entryProgress}
            entryKey={entryKey}
            retryEntries={retryEntries}
            runPlaylist={runPlaylist}
            cancelDownload={cancelDownload}
            cancelEntry={cancelEntry}
            returnHome={returnHome}
            phaseLabels={phaseLabels}
            batchCompleted={batchCompleted}
            batchFailed={batchFailed}
            batchCancelled={batchCancelled}
            activeEntries={activeEntries}
            batchKeys={batchKeys}
            bytesText={bytesText}
            durationText={durationText}
          />
        )}

        {video && !completed && (
          <>
            <button className="home-back" type="button" onClick={() => void returnHome()}>返回首页</button>
            <section className="video-card">
              <div className="thumbnail">
                {video.thumbnail ? <img src={video.thumbnail} alt="" /> : <FileVideo2 size={32} />}
                <span>{durationText(video.duration)}</span>
              </div>
              <div className="video-copy">
                <h2 title={video.title}>{video.title}</h2>
                <p>{video.channel} · {durationText(video.duration)}{video.availableHeights.length > 0 ? ` · 最高 ${Math.max(...video.availableHeights)}p` : ""}</p>
                <small><CheckCircle2 size={13} />视频信息已读取</small>
              </div>
            </section>

            <section className="options-card">
              <label className="field-label">下载格式</label>
              <div className="segments">
                {(["mp4", "mkv", "mp3"] as OutputFormat[]).map((item) => (
                  <button key={item} type="button" className={format === item ? "selected" : ""} onClick={() => setFormat(item)} disabled={running}>
                    <b>{item.toUpperCase()}</b>
                    <span>{item === "mp4" ? "兼容" : item === "mkv" ? "原画" : "音频"}</span>
                  </button>
                ))}
              </div>

              <div className="option-grid">
                {format !== "mp3" ? (
                  <label className="select-field">
                    <span>画质</span>
                    <div><select value={quality} onChange={(event) => setQuality(event.target.value as Quality)} disabled={running}>
                      <option value="1080">1080p</option>
                      <option value="2160">4K (2160p)</option>
                      <option value="best">最高画质</option>
                    </select><ChevronDown size={15} /></div>
                  </label>
                ) : (
                  <label className="select-field">
                    <span>音质</span>
                    <div><select disabled><option>320 kbps</option></select><ChevronDown size={15} /></div>
                  </label>
                )}
                <label className="select-field">
                  <span>字幕（独立 SRT）</span>
                  <div><select value={subtitleKey} onChange={(event) => setSubtitleKey(event.target.value)} disabled={running}>
                    <option value="none">不下载</option>
                    {video.subtitles.map((item) => (
                      <option key={`${item.language}:${item.automatic}`} value={`${item.language}:${item.automatic ? "auto" : "manual"}`}>
                        {item.label}{item.automatic ? " · 自动生成" : " · 人工字幕"}
                      </option>
                    ))}
                  </select><ChevronDown size={15} /></div>
                </label>
              </div>

              {format === "mp4" && (
                <div className={needsTranscode ? "compatibility warning" : "compatibility"}>
                  <ShieldCheck size={18} />
                  <span>
                    <b>兼容 MP4</b>
                    {needsTranscode
                      ? `：${selectedHeight}p 源文件使用 VP9/AV1，下载后将自动转换为 H.264。画质不降低，但处理时间可能较长。`
                      : `：${selectedHeight}p 可直接使用 H.264，完成速度更快。`}
                  </span>
                </div>
              )}

              <div className="location-block">
                <label className="field-label">保存到</label>
                <div className="location-row">
                  <div title={settings.outputDirectory}><Folder size={16} />{settings.outputDirectory || "正在读取下载文件夹…"}</div>
                  <button type="button" onClick={() => void chooseDirectory()} disabled={running}>更改</button>
                </div>
              </div>

              {progress && (
                <section className={`progress-panel ${progress.phase}`} aria-live="polite">
                  <div className="progress-title">
                    <span>{phaseLabels[progress.phase]}</span>
                    <span>{progress.percent == null ? "" : `${Math.round(progress.percent)}%`}</span>
                  </div>
                  <div className="progress-track"><div style={{ width: `${progress.percent ?? 15}%` }} /></div>
                  <div className="progress-meta">
                    <span>{progressDetailText}</span>
                    <span>{[progress.speed, progress.eta && `剩余 ${progress.eta}`].filter(Boolean).join(" · ")}</span>
                  </div>
                  <div className="progress-details">
                    {progress.currentFilename && <span>文件：{progress.currentFilename}</span>}
                    {progress.downloadedBytes && <span>已下载 {bytesText(progress.downloadedBytes).replace("预计 ", "")}{progress.totalBytes ? ` / ${bytesText(progress.totalBytes).replace("预计 ", "")}` : ""}</span>}
                    <span>阶段：{phaseLabels[progress.phase]}</span>
                  </div>
                </section>
              )}

              <button className={running ? "download-button cancelling" : "download-button"} type="button" onClick={() => running ? void cancelDownload() : void startDownload()} disabled={!settings.outputDirectory}>
                {running ? <><Square size={15} fill="currentColor" />取消下载</> : <><Download size={18} />下载 · {bytesText(estimatedSize)}</>}
              </button>
            </section>
          </>
        )}

        {completed && progress && (
          <section className="complete-card">
            <div className="complete-icon"><CheckCircle2 size={42} /></div>
            <h2>{video?.title}</h2>
            <p>{finalOutputPath}</p>
            <div className="complete-actions">
              <button className="primary" type="button" onClick={() => finalOutputPath && void revealItemInDir(finalOutputPath)}>打开文件</button>
              <button className="secondary" type="button" onClick={() => void revealItemInDir(settings.outputDirectory)}><Folder size={16} />打开文件夹</button>
            </div>
            <button className="text-button" type="button" onClick={reset}>下载另一个</button>
          </section>
        )}

        {!playlist && <footer>仅下载你有权保存的内容</footer>}
      </main>

      <SettingsModal
        open={settingsOpen}
        onClose={() => setSettingsOpen(false)}
        tab={settingsTab}
        setTab={setSettingsTab}
        settings={settings}
        setSettings={setSettings}
        maxConcurrentDownloads={maxConcurrentDownloads}
        environment={environment}
        updateStatus={updateStatus}
        checkingUpdate={checkingUpdate}
        onChooseDirectory={chooseDirectory}
        onCheckUpdate={checkUpdate}
        onOpenBuiltInLogin={openBuiltInLogin}
        onSyncFormat={setFormat}
        onSyncQuality={setQuality}
        onSyncSubtitle={setPlaylistSubtitle}
      />

      {sourceChoice && (
        <div className="modal-backdrop" role="presentation">
          <section className="source-modal" role="dialog" aria-modal="true" aria-label="选择下载内容">
            <header><div><h2>{sourceChoice.title}</h2><p>{sourceChoice.description}</p></div><button className="icon-button" type="button" onClick={() => setSourceChoice(null)}><X size={18} /></button></header>
            <div className="source-options">
              {sourceChoice.options.map((option) => <button key={option.url} type="button" onClick={() => { setSourceChoice(null); setUrl(option.url); void parse(option.url, true); }}><strong>{option.label}</strong><span>{option.description}</span></button>)}
            </div>
          </section>
        </div>
      )}

    </div>
  );
}

export default App;
