pragma Singleton

import QtQuick
import Quickshell.Io
import "SettingsModel.js" as SettingsModel

// The one fivebarsd process, shared by the widgets of every monitor's bar. It runs while a widget is
// attached: a QML singleton outlives the widgets, so it would otherwise ping on after the plugin is
// disabled, and a reloaded plugin would leave the old process behind.
QtObject {
  id: root

  readonly property int protocolVersion: 1
  readonly property int maxRetryMs: 30000

  property string daemonPath: "fivebarsd"
  property bool daemonAvailable: true
  property string daemonError: ""
  readonly property bool connected: snapshot !== null

  property var snapshot: null
  readonly property var current: snapshot ?? placeholder

  readonly property string version: current.version ?? ""
  readonly property string status: current.status
  readonly property bool isConnecting: status === "starting" && current.score === null
  readonly property string qualityTitle: current.quality_title
  readonly property string qualityTone: current.quality_tone
  readonly property int bars: current.bars
  readonly property var latestPingMs: current.latest_ping_ms
  readonly property real lossPercent: current.loss_percent
  readonly property bool lossIsKnown: current.loss_is_known
  readonly property string title: current.title
  readonly property var lossDigits: current.loss_digits
  readonly property string tooltip: current.tooltip
  readonly property string hostname: current.hostname
  readonly property string resolvedAddress: current.resolved_address ?? ""
  readonly property string downReason: current.down_reason ?? ""
  readonly property string downReasonText: current.down_reason_text ?? ""
  readonly property string lastError: current.last_error ?? ""
  readonly property var chart: current.chart
  readonly property var session: current.session
  readonly property var allTime: current.all_time

  readonly property var noPings: ({
    sent: 0, replied: 0, lost: 0, loss_percent: 0, average_ms: 0, fastest_ms: 0, slowest_ms: 0
  })
  readonly property var placeholder: ({
    version: "",
    status: daemonAvailable ? "starting" : "down",
    quality_title: daemonAvailable ? "Connecting…" : "Not running",
    quality_tone: daemonAvailable ? "neutral" : "bad",
    bars: 0,
    score: null,
    latest_ping_ms: null,
    loss_percent: 0,
    loss_is_known: false,
    title: daemonAvailable ? "…" : "Failed",
    loss_digits: null,
    tooltip: daemonAvailable ? "Connecting…" : [daemonError, daemonLog].filter(Boolean).join("\n"),
    hostname: "",
    resolved_address: null,
    down_reason: null,
    down_reason_text: daemonAvailable ? null : daemonError,
    last_error: daemonLog,
    chart: { y_max_ms: 150, low_threshold_ms: 100, buckets: [] },
    session: noPings,
    all_time: noPings
  })

  property int users: 0
  property int failures: 0
  property bool stopping: false
  property var startedAt: null
  property int exitCode: 0
  property string daemonLog: ""
  property string configLine: ""

  function addressLineFor(targetHost) {
    const isStale = connected && hostname !== targetHost
    return SettingsModel.addressLine(
      targetHost,
      isStale ? "" : resolvedAddress,
      isStale ? "starting" : status,
      connected ? lastError : daemonError,
      downReasonText)
  }

  function attach() {
    users += 1
    // The bar hands a widget its settings, the daemon's path among them, right after creating it.
    Qt.callLater(ensureRunning)
  }

  // The bar destroys and recreates its widgets when it turns vertical. Waiting keeps the session.
  function detach() {
    users -= 1
    if (users === 0) linger.restart()
  }

  function applyConfig(cfg) {
    const line = JSON.stringify(Object.assign({ type: "set_config" }, cfg)) + "\n"
    if (line === configLine) return
    configLine = line
    daemon.write(line)
  }

  function resetSession() {
    daemon.write('{"type":"reset_session"}\n')
  }

  function resetAllTime() {
    daemon.write('{"type":"reset_all_time"}\n')
  }

  function ensureRunning() {
    if (users === 0 || daemon.running || retry.running) return
    daemonLog = ""
    daemon.running = true
  }

  function stop() {
    stopping = true
    daemon.running = false
  }

  function receive(line) {
    let next
    try {
      next = JSON.parse(line)
    } catch (error) {
      console.warn("fivebars: unreadable line from fivebarsd:", error)
      return
    }
    if (next?.protocol_version !== protocolVersion) {
      snapshot = null
      daemonAvailable = false
      daemonError = "This plugin and fivebarsd have different versions. Update both."
      return
    }
    snapshot = next
    daemonAvailable = true
    daemonError = ""
  }

  function daemonStopped() {
    const hadStarted = startedAt !== null
    const ranFor = hadStarted ? Date.now() - startedAt : 0
    startedAt = null
    snapshot = null
    if (stopping) {
      stopping = false
      ensureRunning()
      return
    }
    daemonAvailable = false
    daemonError = hadStarted
      ? "fivebarsd stopped with exit code " + exitCode
      : "Can’t run “" + daemonPath + "”. Is it installed?"
    if (users === 0) return
    failures = ranFor > maxRetryMs ? 1 : failures + 1
    retry.interval = Math.min(maxRetryMs, 1000 * Math.pow(2, failures - 1))
    retry.restart()
  }

  onDaemonPathChanged: {
    failures = 0
    retry.stop()
    if (daemon.running) stop()
    else Qt.callLater(ensureRunning)
  }

  readonly property Process daemon: Process {
    command: [root.daemonPath, "--format", "ndjson"]
    stdinEnabled: true
    stdout: SplitParser {
      onRead: line => root.receive(line)
    }
    stderr: SplitParser {
      onRead: line => {
        console.warn(line)
        if (line.startsWith("fivebarsd: ")) root.daemonLog = line
      }
    }
    onStarted: {
      root.startedAt = Date.now()
      if (root.configLine) write(root.configLine)
    }
    onExited: exitCode => root.exitCode = exitCode
    // Also emitted, without onExited, when the command cannot be run.
    onRunningChanged: if (!running) root.daemonStopped()
  }

  readonly property Timer retry: Timer {
    onTriggered: root.ensureRunning()
  }

  readonly property Timer linger: Timer {
    interval: 2000
    onTriggered: {
      if (root.users > 0) return
      root.retry.stop()
      if (root.daemon.running) root.stop()
    }
  }
}
