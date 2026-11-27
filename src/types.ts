export type OutputFormat = "mp4" | "mkv" | "mp3";
export type Quality = "1080" | "2160" | "best";
export type EntryState = "pending" | "downloading" | "completed" | "failed" | "cancelled";
export type QueueFilter = "all" | EntryState;

export interface EnvironmentInfo {
  outputDirectory: string;
  browsers: string[];
  ytDlpAvailable: boolean;
  ffmpegAvailable: boolean;
  ffprobeAvailable: boolean;
  ytDlpVersion?: string;
  ffmpegVersion?: string;
  embeddedLogin: boolean;
}

export interface YtDlpUpdateStatus {
  currentVersion?: string;
  latestVersion?: string;
  lastChecked?: number;
  updateAvailable: boolean;
  updated: boolean;
  message: string;
}

export interface SourceChoice {
  title: string;
  description: string;
  options: Array<{ label: string; description: string; url: string }>;
}

export interface PendingLink {
  id: string;
  url: string;
}

export interface SubtitleOption {
  language: string;
  label: string;
  automatic: boolean;
}

export interface VideoInfo {
  id: string;
  title: string;
  channel: string;
  duration: number;
  thumbnail?: string;
  availableHeights: number[];
  h264Heights: number[];
  subtitles: SubtitleOption[];
  estimatedSizes: Record<string, number>;
  supportsHttpFragments: boolean;
}

export interface PlaylistEntry {
  id: string;
  title: string;
  url: string;
  channel: string;
  duration: number;
  thumbnail?: string;
  index: number;
  available: boolean;
  availableHeights: number[];
  h264Heights: number[];
  subtitles: SubtitleOption[];
  estimatedSizes: Record<string, number>;
  supportsHttpFragments: boolean;
}

export interface PlaylistInfo {
  id: string;
  title: string;
  channel: string;
  thumbnail?: string;
  entries: PlaylistEntry[];
  unavailableCount: number;
  partial: boolean;
  interruptionMessage?: string;
}

export type ParseResult =
  | { kind: "video"; data: VideoInfo }
  | { kind: "playlist"; data: PlaylistInfo };

export interface ParseProgress {
  parseId: string;
  phase: "connecting" | "enumerating" | "completed";
  sourceKind: "video" | "playlist" | "channel";
  foundCount: number;
  totalCount?: number;
  latestTitle?: string;
  message: string;
}

export interface AppSettings {
  outputDirectory: string;
  browser: string | null;
  defaultFormat: OutputFormat;
  defaultQuality: Quality;
  theme: "system" | "light" | "dark";
  closeToTray: boolean;
  concurrentDownloads: number;
  speedLimitKbps: number;
  preferredSubtitle: "none" | "best" | "zh" | "en";
  createPlaylistFolder: boolean;
  autoNumberPlaylist: boolean;
}

export interface TaskProgress {
  taskId: string;
  phase:
    | "preparing"
    | "downloading"
    | "subtitle"
    | "merging"
    | "transcoding"
    | "verifying"
    | "completed"
    | "failed"
    | "cancelled";
  percent: number | null;
  speed?: string;
  eta?: string;
  message: string;
  outputPath?: string;
  subtitlePath?: string;
  downloadedBytes?: number;
  totalBytes?: number;
  currentFilename?: string;
  itemIndex?: number;
  itemTotal?: number;
  completedCount?: number;
  failedCount?: number;
}

export interface DownloadRequest {
  taskId: string;
  url: string;
  title: string;
  outputDirectory: string;
  outputFormat: OutputFormat;
  quality: Quality;
  subtitle?: SubtitleOption;
  browser?: string;
  availableHeights: number[];
  h264Heights: number[];
  duration: number;
  estimatedBytes?: number;
  supportsHttpFragments: boolean;
  filenamePrefix?: string;
  speedLimitKbps?: number;
}
