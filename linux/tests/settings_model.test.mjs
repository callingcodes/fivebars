import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { test } from "node:test"

import Model from "../omarchy-plugin/SettingsModel.js"

const ID = "com.callingcodes.fivebars"
const manifest = JSON.parse(readFileSync(new URL("../../manifest.json", import.meta.url), "utf8"))

test("the defaults and options are the ones in manifest.json", () => {
  assert.deepEqual(Model.DEFAULTS, manifest.barWidget.defaults)
  const options = key => manifest.barWidget.schema.find(field => field.key === key).options
  assert.deepEqual(Model.DISPLAY_OPTIONS.map(option => option.value), options("display"))
  assert.deepEqual(Model.LOSS_MODE_OPTIONS.map(option => option.value), options("lossMode"))
})

test("missing, null and unusable settings read as the defaults", () => {
  const unusable = {
    hostname: "  ", pingIntervalSecs: "soon", slowPingThresholdMs: "", display: "hologram",
    lossMode: 3, notifications: "maybe", daemonPath: ""
  }
  const nulls = Object.fromEntries(Object.keys(Model.DEFAULTS).map(key => [key, null]))
  for (const raw of [undefined, null, {}, nulls, unusable]) {
    assert.deepEqual(Model.normalizeSettings(raw), Model.DEFAULTS)
  }
})

test("strings from `omarchy bar set` read as typed values", () => {
  assert.deepEqual(
    Model.normalizeSettings({
      hostname: " example.com ", pingIntervalSecs: "5", slowPingThresholdMs: "250", display: "iconOnly",
      lossMode: "always", notifications: "true", daemonPath: " /opt/fivebarsd "
    }),
    {
      hostname: "example.com", pingIntervalSecs: 5, slowPingThresholdMs: 250, display: "iconOnly",
      lossMode: "always", notifications: true, daemonPath: "/opt/fivebarsd"
    }
  )
  assert.equal(Model.normalizeSettings({ notifications: true }).notifications, true)
  assert.equal(Model.normalizeSettings({ notifications: "false" }).notifications, false)
})

test("numbers are rounded and clamped", () => {
  const interval = value => Model.normalizeSettings({ pingIntervalSecs: value }).pingIntervalSecs
  const threshold = value => Model.normalizeSettings({ slowPingThresholdMs: value }).slowPingThresholdMs
  assert.deepEqual([0, -5, 2.4, 2.6, 60, 120].map(interval), [1, 1, 2, 3, 60, 60])
  assert.deepEqual([1, 50, 123.4, 2000, 9999].map(threshold), [50, 50, 123, 2000, 2000])
})

test("the daemon gets its own names for the settings", () => {
  const settings = Model.normalizeSettings({ hostname: "example.com", notifications: "true", display: "iconOnly" })
  assert.deepEqual(Model.buildDaemonConfig(settings), {
    hostname: "example.com",
    ping_interval_secs: 1,
    slow_ping_threshold_ms: 100,
    loss_mode: "whenLossy",
    notifications: true
  })
})

test("a typed interval is clamped, and anything but a whole number reverts", () => {
  const typed = { "5": 5, " 45 ": 45, "0": 1, "-3": 1, "120": 60 }
  for (const [text, seconds] of Object.entries(typed)) assert.equal(Model.parseInterval(text, 7), seconds, text)
  for (const text of ["", "  ", "abc", "5s", "2.5", "NaN", "Infinity"]) assert.equal(Model.parseInterval(text, 7), 7, text)
})

test("every threshold the slider can reach survives a round trip", () => {
  for (let ms = 50; ms <= 2000; ms += 10) {
    assert.equal(Model.sliderToThreshold(Model.thresholdToSlider(ms)), ms)
  }
})

test("the slider snaps to 10 ms, stays in range and is logarithmic", () => {
  assert.equal(Model.sliderToThreshold(Math.log(104)), 100)
  assert.equal(Model.sliderToThreshold(Math.log(106)), 110)
  assert.equal(Model.sliderToThreshold(Math.log(10)), 50)
  assert.equal(Model.sliderToThreshold(Math.log(5000)), 2000)
  assert.equal(Model.sliderToThreshold((Math.log(50) + Math.log(2000)) / 2), 320)
})

test("the address line shows the address or the resolver's state", () => {
  assert.equal(Model.addressLine("example.com", "93.184.215.14", "up", "", ""), "93.184.215.14")
  assert.equal(Model.addressLine("1.1.1.1", "1.1.1.1", "up", "", ""), "")
  assert.equal(
    Model.addressLine("nope.invalid", "", "down", "lookup failed", "Can’t find host “nope.invalid”"),
    "Can’t find host “nope.invalid”"
  )
  assert.equal(Model.addressLine("example.com", "", "starting", "", ""), "Resolving…")
  assert.equal(Model.addressLine("example.com", "", "down", "", "No replies for 8 s"), "Resolving…")
})

test("a change is stored typed, beside the keys the window does not edit", () => {
  const current = { daemonPath: "/opt/fivebarsd", futureKey: { nested: [1] }, pingIntervalSecs: "5" }
  const before = structuredClone(current)
  assert.deepEqual(Model.mergeEntry(current, ID, { hostname: " example.com ", notifications: true }), {
    id: ID,
    daemonPath: "/opt/fivebarsd",
    futureKey: { nested: [1] },
    pingIntervalSecs: 5,
    hostname: "example.com",
    notifications: true
  })
  assert.deepEqual(current, before)
})

test("a setting changed back to its default leaves shell.json", () => {
  const current = { id: "something.else", hostname: "example.com", lossMode: "always" }
  assert.deepEqual(Model.mergeEntry(current, ID, { hostname: "1.1.1.1" }), { id: ID, lossMode: "always" })
  assert.deepEqual(Model.mergeEntry(undefined, ID, { display: "iconAndText" }), { id: ID })
})

test("restoring the defaults keeps the daemon's path and unknown keys", () => {
  const current = {
    hostname: "example.com", pingIntervalSecs: 5, slowPingThresholdMs: 200, display: "iconOnly",
    lossMode: "off", notifications: true, daemonPath: "/opt/fivebarsd", futureKey: 1
  }
  const restored = Model.restoreDefaultsEntry(current, ID)
  assert.deepEqual(restored, { id: ID, daemonPath: "/opt/fivebarsd", futureKey: 1 })
  assert.deepEqual(Model.normalizeSettings(restored), { ...Model.DEFAULTS, daemonPath: "/opt/fivebarsd" })
})
