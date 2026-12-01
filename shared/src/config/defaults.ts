export const DEFAULTS = {
  SERVER: {
    PORT: 5003,
    HOST: '0.0.0.0',
    CORS_ORIGIN: 'http://localhost:5173',
  },

  FRONTEND: {
    PORT: 5173,
    HOST: '0.0.0.0',
  },

  OPENCODE: {
    PORT: 5551,
    HOST: '127.0.0.1',
    HEALTH_WATCH_ENABLED: true,
    HEALTH_POLL_MS: 30000,
    HEALTH_FAILURE_THRESHOLD: 2,
  },

  PREVIEW: {
    PORT: 5004,
  },

  DATABASE: {
    PATH: './data/opencode.db',
  },

  WORKSPACE: {
    BASE_PATH: './workspace',
    REPOS_DIR: 'repos',
    SCHEDULE_WORKTREES_DIR: 'schedule-worktrees',
    CONFIG_DIR: '.config/opencode',
  },

  SANDBOX: {
    MSB_PATH: 'msb',
    IMAGE: 'docker.io/cstechdev/ocm-sandbox@sha256:9df035cfb1a7c367bac6edbfd660d084b08e02faa051a93e0a6e381272b85342',
    MEMORY: '4G',
    CPUS: 2,
    EXEC_USER: 'node',
    NET: 'public',
    START_TIMEOUT_MS: 300000,
    EXEC_TIMEOUT_MS: 600000,
  },

  TIMEOUTS: {
    PROCESS_START_WAIT_MS: 2000,
    PROCESS_VERIFY_WAIT_MS: 1000,
    HEALTH_CHECK_TIMEOUT_MS: 30000,
  },

  FILE_LIMITS: {
    MAX_SIZE_MB: 50,
    MAX_UPLOAD_SIZE_MB: 50,
  },

  LOGGING: {
    DEBUG: false,
    LOG_LEVEL: 'info',
  },

  LOGS: {
    BUFFER_CAPACITY: 2000,
    MAX_ENTRY_LENGTH: 4000,
    DEFAULT_PAGE_SIZE: 500,
    MAX_PAGE_SIZE: 1000,
    POLL_INTERVAL_MS: 3000,
  },

  SSE: {
    RECONNECT_DELAY_MS: 1000,
    MAX_RECONNECT_DELAY_MS: 30000,
    CONNECT_TIMEOUT_MS: 10000,
    IDLE_GRACE_PERIOD_MS: 5000,
    HEARTBEAT_INTERVAL_MS: 30000,
    STALL_THRESHOLD_MS: 90000,
    WATCHDOG_TICK_MS: 15000,
  },
} as const

export const ALLOWED_MIME_TYPES = [
  'text/plain',
  'text/html',
  'text/css',
  'text/javascript',
  'text/typescript',
  'application/json',
  'application/xml',
  'image/png',
  'image/jpeg',
  'image/gif',
  'image/svg+xml',
  'application/pdf',
  'application/zip',
  'text/markdown',
  'application/octet-stream',
  'application/gzip', 'application/x-gzip', 'application/x-tar', 'application/gtar',
  'application/x-7z-compressed', 'application/vnd.rar', 'application/x-bzip2', 'application/x-xz',
  'application/x-msdownload', 'application/x-ms-installer', 'application/vnd.android.package-archive',
  'application/x-iso9660-image', 'application/x-apple-diskimage',
  'application/x-debian-package', 'application/vnd.debian.binary-package', 'application/x-rpm',
  'application/java-archive', 'application/x-jar', 'application/wasm',
  'application/msword', 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
  'application/vnd.ms-excel', 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
  'application/vnd.ms-powerpoint', 'application/vnd.openxmlformats-officedocument.presentationml.presentation',
  'application/vnd.oasis.opendocument.text', 'application/vnd.oasis.opendocument.spreadsheet',
  'application/rtf', 'application/epub+zip', 'application/graphql',
  'application/yaml', 'application/x-yaml', 'text/csv', 'text/yaml', 'text/tab-separated-values',
  'text/x-shellscript', 'text/x-python', 'text/x-go', 'text/x-rust', 'text/x-c', 'text/x-cpp', 'text/x-java-source',
  'image/webp', 'image/bmp', 'image/tiff', 'image/x-icon', 'image/heic', 'image/avif',
  'video/mp4', 'video/webm', 'video/x-matroska', 'video/quicktime', 'video/x-msvideo', 'video/mpeg', 'video/x-flv',
  'audio/mpeg', 'audio/wav', 'audio/x-wav', 'audio/ogg', 'audio/flac', 'audio/aac', 'audio/webm', 'audio/mp4', 'audio/midi',
  'font/woff', 'font/woff2', 'font/ttf', 'font/otf', 'application/font-woff', 'application/x-font-ttf',
  'application/x-sh', 'application/sql', 'application/x-sqlite3', 'application/vnd.sqlite3',
] as const

export const GIT_PROVIDERS = {
  GITHUB: 'github.com',
  GITLAB: 'gitlab.com',
  BITBUCKET: 'bitbucket.org',
} as const

export const OPENCODE_CONFIG_SOURCE_NAMES = ['opencode.json', 'opencode.jsonc'] as const
export type OpenCodeConfigSourceName = (typeof OPENCODE_CONFIG_SOURCE_NAMES)[number]

export const LEGACY_OPENCODE_CONFIG_SOURCE_NAME = 'config.json'

export type Config = typeof DEFAULTS
export type AllowedMimeType = (typeof ALLOWED_MIME_TYPES)[number]
export type GitProvider = (typeof GIT_PROVIDERS)[keyof typeof GIT_PROVIDERS]
