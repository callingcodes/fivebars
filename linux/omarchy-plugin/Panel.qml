pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Shapes
import qs.Commons as Commons
import qs.Ui as Ui
import "SettingsModel.js" as SettingsModel

Ui.PopupCard {
  id: root

  signal openSettingsRequested(bool focusHost)
  signal openAboutRequested()

  readonly property color foreground: Commons.Color.popups.text
  readonly property color secondary: Qt.alpha(foreground, 0.65)
  readonly property color tertiary: Qt.alpha(foreground, 0.35)
  readonly property bool isDown: FivebarsService.status === "down"

  readonly property color good: SettingsModel.goodColor(Commons.Color.popups.background.hslLightness > 0.5)
  // Omarchy 4.0 has no warning colour.
  readonly property color warn: Commons.Color.warning ?? "#ff9f0a"
  readonly property color bad: Commons.Color.urgent

  function toneColor(tone) {
    switch (tone) {
    case "good": return good
    case "warn": return warn
    case "bad": return bad
    default: return secondary
    }
  }

  function wholeMs(value) {
    return Math.round(value) + " ms"
  }

  function statMs(value) {
    return value.toFixed(value >= 100 ? 0 : 1) + " ms"
  }

  function percent(value) {
    return value === 0 ? "0%" : value.toFixed(1) + "%"
  }

  function count(value) {
    return value.toLocaleString(Qt.locale(), "f", 0)
  }

  contentWidth: fittedContentWidth(Commons.Style.space(320))
  contentHeight: fittedContentHeight(body.implicitHeight)

  component Label: Text {
    textFormat: Text.PlainText
    color: root.foreground
    font.family: Commons.Style.font.family
    font.pixelSize: Commons.Style.font.body
    font.features: { "tnum": 1 }
  }

  component Caption: Label {
    color: root.secondary
    font.pixelSize: Commons.Style.font.bodySmall
  }

  component DashedLine: Shape {
    id: dashes

    height: 1

    ShapePath {
      strokeColor: root.tertiary
      strokeWidth: 1
      strokeStyle: ShapePath.DashLine
      dashPattern: [2, 3]
      fillColor: "transparent"
      startX: 0
      startY: 0.5

      PathLine {
        x: dashes.width
        y: 0.5
      }
    }
  }

  Loader {
    id: body

    width: parent?.width ?? 0
    active: root.open || root.visible
    sourceComponent: ColumnLayout {
      spacing: Commons.Style.space(12)

      RowLayout {
        Layout.fillWidth: true
        spacing: Commons.Style.space(10)

        SignalBars {
          Layout.alignment: Qt.AlignTop
          active: root.isDown ? 0 : FivebarsService.bars
          activeColor: root.toneColor(FivebarsService.qualityTone)
          inactiveColor: Qt.alpha(root.foreground, 0.2)
          barWidth: Commons.Style.space(3)
          barHeight: Commons.Style.space(16)
          spacing: Commons.Style.space(2)
        }

        ColumnLayout {
          Layout.fillWidth: true
          Layout.alignment: Qt.AlignTop
          spacing: Commons.Style.space(1)

          Label {
            Layout.fillWidth: true
            text: FivebarsService.qualityTitle
            elide: Text.ElideRight
            font.pixelSize: Commons.Style.font.subtitle
            font.bold: true
          }

          Caption {
            readonly property string address: FivebarsService.resolvedAddress

            Layout.fillWidth: true
            text: root.isDown ? FivebarsService.downReasonText
              : address === "" || address === FivebarsService.hostname ? FivebarsService.hostname
              : FivebarsService.hostname + " · " + address
            wrapMode: Text.Wrap
            maximumLineCount: 3
            elide: Text.ElideRight
          }
        }

        ColumnLayout {
          Layout.alignment: Qt.AlignTop
          spacing: Commons.Style.space(1)

          Label {
            Layout.alignment: Qt.AlignRight
            text: root.isDown ? "Down"
              : FivebarsService.latestPingMs === null ? "–"
              : root.wholeMs(FivebarsService.latestPingMs)
            color: root.isDown ? root.bad : root.foreground
            font.pixelSize: Commons.Style.font.display
            font.bold: true
          }

          Caption {
            Layout.alignment: Qt.AlignRight
            visible: FivebarsService.lossIsKnown && !root.isDown && !FivebarsService.isConnecting
            text: Math.round(FivebarsService.lossPercent) + "% loss"
            color: FivebarsService.lossPercent > 0 ? root.warn : root.secondary
          }
        }
      }

      ColumnLayout {
        Layout.fillWidth: true
        spacing: Commons.Style.space(6)

        RowLayout {
          Layout.fillWidth: true
          spacing: Commons.Style.space(6)

          Caption {
            Layout.fillWidth: true
            text: "Last 5 minutes"
          }

          // A Shape's implicit size follows what it draws, which here follows its width.
          DashedLine {
            Layout.preferredWidth: Commons.Style.space(12)
            Layout.preferredHeight: 1
          }

          Caption {
            text: "slow above " + root.wholeMs(FivebarsService.chart.low_threshold_ms)
          }
        }

        Item {
          id: chart

          readonly property var buckets: FivebarsService.chart.buckets
          readonly property real yMax: FivebarsService.chart.y_max_ms
          readonly property real lowThreshold: FivebarsService.chart.low_threshold_ms
          readonly property bool isEmpty: buckets.every(bucket => bucket.worst_rtt_ms === null && !bucket.lost)

          Layout.fillWidth: true
          implicitHeight: Commons.Style.space(64)

          Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: 1
            color: Qt.alpha(root.foreground, 0.15)
          }

          DashedLine {
            visible: !chart.isEmpty && chart.lowThreshold <= chart.yMax
            y: Math.round(chart.height * (1 - chart.lowThreshold / chart.yMax))
            width: parent.width
          }

          Row {
            id: columns

            anchors.fill: parent
            spacing: Commons.Style.space(2)

            Repeater {
              // A count, not the array, so that a ping updates the bars instead of rebuilding them.
              model: chart.buckets.length

              Item {
                id: column

                required property int index
                // Undefined for a moment when a slower interval leaves fewer buckets.
                readonly property var rtt: chart.buckets[index]?.worst_rtt_ms ?? null
                readonly property bool lost: chart.buckets[index]?.lost ?? false

                width: (columns.width - columns.spacing * (chart.buckets.length - 1)) / chart.buckets.length
                height: columns.height

                Rectangle {
                  anchors.bottom: parent.bottom
                  width: parent.width
                  visible: column.rtt !== null || column.lost
                  height: column.rtt === null ? parent.height
                    : Math.max(3, parent.height * Math.min(column.rtt, chart.yMax) / chart.yMax)
                  topLeftRadius: 2
                  topRightRadius: 2
                  color: root.toneColor(chart.buckets[column.index]?.tone)
                  opacity: column.rtt === null ? 0.85 : 1

                  Rectangle {
                    y: 3
                    width: parent.width
                    height: 1
                    visible: column.rtt > chart.yMax
                    color: Qt.alpha(Commons.Color.popups.background, 0.6)
                  }
                }
              }
            }
          }

          Caption {
            anchors.centerIn: parent
            visible: chart.isEmpty
            text: "Waiting for replies…"
          }
        }
      }

      GridLayout {
        id: stats

        readonly property var session: FivebarsService.session
        readonly property var allTime: FivebarsService.allTime
        readonly property var cells: [
          ["", "Session", "All Time"],
          ["Pings sent", root.count(session.sent), root.count(allTime.sent)],
          ["Replies lost", root.count(session.lost), root.count(allTime.lost)],
          ["Packet loss", root.percent(session.loss_percent), root.percent(allTime.loss_percent)],
          ["Average", replyMs(session, session.average_ms), replyMs(allTime, allTime.average_ms)],
          ["Fastest", replyMs(session, session.fastest_ms), replyMs(allTime, allTime.fastest_ms)],
          ["Slowest", replyMs(session, session.slowest_ms), replyMs(allTime, allTime.slowest_ms)]
        ]

        function replyMs(counter, value) {
          return counter.replied > 0 ? root.statMs(value) : "–"
        }

        Layout.fillWidth: true
        columns: 3
        columnSpacing: Commons.Style.space(12)
        rowSpacing: Commons.Style.space(4)

        Repeater {
          model: stats.cells.length * stats.columns

          Label {
            required property int index
            readonly property int row: Math.floor(index / stats.columns)
            readonly property int column: index % stats.columns

            Layout.fillWidth: column === 0
            Layout.minimumWidth: column === 0 ? 0 : Commons.Style.space(72)
            horizontalAlignment: column === 0 ? Text.AlignLeft : Text.AlignRight
            text: stats.cells[row][column]
            color: column === 0 ? root.secondary : root.foreground
            font.bold: row === 0
          }
        }
      }

      Ui.Button {
        Layout.fillWidth: true
        leftAlign: true
        visible: root.isDown
        foreground: root.foreground
        text: "Change Host…"
        onClicked: root.openSettingsRequested(true)
      }

      Ui.PanelSeparator {
        Layout.fillWidth: true
        foreground: root.foreground
      }

      ColumnLayout {
        id: actions

        property bool confirming: false

        Layout.fillWidth: true
        spacing: Commons.Style.space(4)

        Ui.Button {
          Layout.fillWidth: true
          leftAlign: true
          enabled: FivebarsService.connected
          opacity: enabled ? 1 : 0.5
          foreground: root.foreground
          text: "Reset Session Stats"
          onClicked: FivebarsService.resetSession()
        }

        Ui.Button {
          Layout.fillWidth: true
          leftAlign: true
          visible: !actions.confirming
          enabled: FivebarsService.connected
          opacity: enabled ? 1 : 0.5
          foreground: root.foreground
          text: "Reset All Time Stats…"
          onClicked: actions.confirming = true
        }

        Label {
          Layout.fillWidth: true
          visible: actions.confirming
          text: "Reset the all time stats for " + FivebarsService.hostname + "?"
          wrapMode: Text.Wrap
        }

        RowLayout {
          Layout.fillWidth: true
          visible: actions.confirming
          spacing: Commons.Style.space(8)

          Ui.Button {
            Layout.fillWidth: true
            bordered: true
            foreground: root.foreground
            text: "Cancel"
            onClicked: actions.confirming = false
          }

          Ui.Button {
            Layout.fillWidth: true
            bordered: true
            enabled: FivebarsService.connected
            opacity: enabled ? 1 : 0.5
            foreground: root.bad
            text: "Reset"
            onClicked: {
              FivebarsService.resetAllTime()
              actions.confirming = false
            }
          }
        }
      }

      Ui.PanelSeparator {
        Layout.fillWidth: true
        foreground: root.foreground
      }

      ColumnLayout {
        Layout.fillWidth: true
        spacing: Commons.Style.space(4)

        Ui.Button {
          Layout.fillWidth: true
          leftAlign: true
          foreground: root.foreground
          text: "Settings…"
          onClicked: root.openSettingsRequested(false)
        }

        Ui.Button {
          Layout.fillWidth: true
          leftAlign: true
          foreground: root.foreground
          text: "About Fivebars"
          onClicked: root.openAboutRequested()
        }
      }
    }
  }
}
