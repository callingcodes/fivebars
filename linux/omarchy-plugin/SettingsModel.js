var DEFAULTS = {
  hostname: "1.1.1.1",
  pingIntervalSecs: 1,
  slowPingThresholdMs: 100,
  display: "iconAndText",
  lossMode: "whenLossy",
  notifications: false,
  daemonPath: "fivebarsd"
}

var PREFERENCE_KEYS = [
  "hostname", "pingIntervalSecs", "slowPingThresholdMs", "display", "lossMode", "notifications"
]

var DISPLAY_OPTIONS = [
  { value: "iconAndText", label: "Icon and Text" },
  { value: "iconOnly", label: "Icon Only" },
  { value: "textOnly", label: "Text Only" }
]

var LOSS_MODE_OPTIONS = [
  { value: "off", label: "Off" },
  { value: "whenLossy", label: "When There's Loss" },
  { value: "always", label: "Always" }
]

var INTERVAL_MIN = 1
var INTERVAL_MAX = 60
var THRESHOLD_MIN = 50
var THRESHOLD_MAX = 2000

function clamp(value, min, max) {
  return Math.min(max, Math.max(min, value))
}

function trimmedText(value, fallback) {
  if (value === undefined || value === null) return fallback
  return String(value).trim() || fallback
}

function wholeNumber(value, min, max, fallback) {
  var isNumeric = typeof value === "number" || (typeof value === "string" && value.trim() !== "")
  var number = isNumeric ? Math.round(Number(value)) : NaN
  return Number.isFinite(number) ? clamp(number, min, max) : fallback
}

function optionValue(value, options, fallback) {
  return options.some(function(option) { return option.value === value }) ? value : fallback
}

// `omarchy bar set` stores strings unless it is told --json, and the daemon refuses a whole
// command over one value of the wrong type.
function normalizeSettings(raw) {
  var stored = raw || {}
  return {
    hostname: trimmedText(stored.hostname, DEFAULTS.hostname),
    pingIntervalSecs: wholeNumber(
      stored.pingIntervalSecs, INTERVAL_MIN, INTERVAL_MAX, DEFAULTS.pingIntervalSecs),
    slowPingThresholdMs: wholeNumber(
      stored.slowPingThresholdMs, THRESHOLD_MIN, THRESHOLD_MAX, DEFAULTS.slowPingThresholdMs),
    display: optionValue(stored.display, DISPLAY_OPTIONS, DEFAULTS.display),
    lossMode: optionValue(stored.lossMode, LOSS_MODE_OPTIONS, DEFAULTS.lossMode),
    notifications: String(stored.notifications) === "true",
    daemonPath: trimmedText(stored.daemonPath, DEFAULTS.daemonPath)
  }
}

function buildDaemonConfig(normalized) {
  return {
    hostname: normalized.hostname,
    ping_interval_secs: normalized.pingIntervalSecs,
    slow_ping_threshold_ms: normalized.slowPingThresholdMs,
    loss_mode: normalized.lossMode,
    notifications: normalized.notifications
  }
}

function parseInterval(text, fallback) {
  var trimmed = String(text).trim()
  return /^[+-]?\d+$/.test(trimmed) ? clamp(Number(trimmed), INTERVAL_MIN, INTERVAL_MAX) : fallback
}

function thresholdToSlider(ms) {
  return Math.log(ms)
}

function sliderToThreshold(sliderValue) {
  return clamp(Math.round(Math.exp(sliderValue) / 10) * 10, THRESHOLD_MIN, THRESHOLD_MAX)
}

function addressLine(hostname, resolvedAddress, status, lastError, downReasonText) {
  if (resolvedAddress) return resolvedAddress === hostname ? "" : resolvedAddress
  if (status === "down" && lastError) return downReasonText || ""
  return "Resolving…"
}

function goodColor(isLightBackground) {
  return isLightBackground ? "#248a3d" : "#30d158"
}

function mergeEntry(currentRaw, moduleName, patch) {
  var entry = Object.assign({}, currentRaw, patch, { id: moduleName })
  var normalized = normalizeSettings(entry)
  PREFERENCE_KEYS.forEach(function(key) {
    if (normalized[key] === DEFAULTS[key]) delete entry[key]
    else entry[key] = normalized[key]
  })
  return entry
}

function restoreDefaultsEntry(currentRaw, moduleName) {
  var entry = Object.assign({}, currentRaw, { id: moduleName })
  PREFERENCE_KEYS.forEach(function(key) { delete entry[key] })
  return entry
}

if (typeof module !== "undefined") {
  module.exports = {
    DEFAULTS: DEFAULTS,
    PREFERENCE_KEYS: PREFERENCE_KEYS,
    DISPLAY_OPTIONS: DISPLAY_OPTIONS,
    LOSS_MODE_OPTIONS: LOSS_MODE_OPTIONS,
    normalizeSettings: normalizeSettings,
    buildDaemonConfig: buildDaemonConfig,
    parseInterval: parseInterval,
    thresholdToSlider: thresholdToSlider,
    sliderToThreshold: sliderToThreshold,
    addressLine: addressLine,
    goodColor: goodColor,
    mergeEntry: mergeEntry,
    restoreDefaultsEntry: restoreDefaultsEntry
  }
}
