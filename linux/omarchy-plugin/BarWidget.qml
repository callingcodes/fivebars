import QtQuick
import qs.Commons as Commons
import qs.Ui as Ui

Ui.BarWidget {
  id: root

  moduleName: "com.callingcodes.fivebars"
  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  readonly property string display: choice("display", ["iconAndText", "iconOnly", "textOnly"], "iconAndText")
  readonly property bool isDown: FivebarsService.status === "down"
  readonly property color foreground: isDown
    ? (bar?.urgent ?? Commons.Color.urgent)
    : (bar?.barForeground ?? Commons.Color.foreground)

  property bool popupOpen: false

  // The bar and the popup close the panel through this name.
  function close() {
    popupOpen = false
  }

  // `omarchy bar set` stores strings unless it is told --json, and the daemon refuses a whole
  // command over one value of the wrong type.
  function choice(name, options, fallback) {
    const value = setting(name, fallback)
    return options.includes(value) ? value : fallback
  }

  function wholeNumber(name, min, max, fallback) {
    const value = Math.round(Number(setting(name, fallback)))
    return Number.isFinite(value) ? Math.min(max, Math.max(min, value)) : fallback
  }

  function text(name, fallback) {
    return String(setting(name, fallback)).trim() || fallback
  }

  function applySettings() {
    FivebarsService.daemonPath = text("daemonPath", "fivebarsd")
    FivebarsService.applyConfig({
      hostname: text("hostname", "1.1.1.1"),
      ping_interval_secs: wholeNumber("pingIntervalSecs", 1, 60, 1),
      slow_ping_threshold_ms: wholeNumber("slowPingThresholdMs", 50, 2000, 100),
      loss_mode: choice("lossMode", ["off", "whenLossy", "always"], "whenLossy"),
      notifications: String(setting("notifications", false)) === "true"
    })
  }

  // Later, because the empty default announces itself too, before the bar hands over the real ones.
  onSettingsChanged: Qt.callLater(applySettings)
  Component.onCompleted: FivebarsService.attach()
  Component.onDestruction: FivebarsService.detach()

  Ui.WidgetButton {
    id: button

    anchors.fill: parent
    bar: root.bar
    labelVisible: false
    hasVisualContent: true
    fixedWidth: root.vertical ? root.barSize : content.width + scaledHorizontalMargin * 2
    fixedHeight: root.vertical ? content.height + scaledVerticalPadding * 2 : root.barSize
    tooltipText: FivebarsService.tooltip
    onPressed: mouseButton => {
      if (mouseButton !== Qt.MiddleButton) root.popupOpen = !root.popupOpen
    }

    Grid {
      id: content

      anchors.centerIn: parent
      columns: root.vertical ? 1 : 2
      spacing: Commons.Style.space(5)
      horizontalItemAlignment: Grid.AlignHCenter
      verticalItemAlignment: Grid.AlignVCenter

      Item {
        visible: root.display !== "textOnly"
        width: bars.width
        height: bars.height

        SignalBars {
          id: bars

          visible: !root.isDown
          active: FivebarsService.bars
          activeColor: root.foreground
          barWidth: Commons.Style.space(3)
          barHeight: Commons.Style.space(13)
        }

        Text {
          anchors.centerIn: parent
          visible: root.isDown
          textFormat: Text.PlainText
          text: "󰀪"
          color: root.foreground
          font.family: button.fontFamily
          font.pixelSize: bars.barHeight
        }
      }

      Item {
        visible: root.display !== "iconOnly"
        width: root.vertical ? title.height : title.width
        height: root.vertical ? title.width : title.height

        Text {
          id: title

          anchors.centerIn: parent
          width: Math.max(implicitWidth, Math.ceil(widestTitles.implicitWidth))
          rotation: root.vertical ? 90 : 0
          textFormat: Text.PlainText
          text: FivebarsService.title
          color: root.foreground
          font.family: button.fontFamily
          font.pixelSize: button.fontSize
          font.features: { "tnum": 1 }
        }

        Text {
          id: widestTitles

          readonly property string lossSuffix: FivebarsService.lossDigits
            ? " (" + "8".repeat(FivebarsService.lossDigits) + "%)" : ""

          visible: false
          textFormat: Text.PlainText
          text: ["88ms" + lossSuffix, "8.8s" + lossSuffix, "Failed"].join("\n")
          font: title.font
        }
      }
    }
  }

  Panel {
    anchorItem: root
    bar: root.bar
    owner: root
    open: root.popupOpen
  }
}
