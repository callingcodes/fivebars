import QtQuick
import QtQuick.Layouts
import Quickshell.Io
import qs.Commons as Commons
import qs.Ui as Ui
import "SettingsModel.js" as SettingsModel

ModalWindow {
  id: root

  required property BarWidget widget
  readonly property string website: "https://callingcodes.com/fivebars"

  cardWidth: Commons.Style.space(340)
  onDismissed: widget.closeModal()

  FileView {
    id: manifest

    path: Qt.resolvedUrl("../../manifest.json")
    blockLoading: true
  }

  readonly property string pluginVersion: {
    try {
      return JSON.parse(manifest.text()).version || ""
    } catch (_) {
      return ""
    }
  }

  readonly property string versionLabel: {
    const daemon = FivebarsService.version
    if (pluginVersion && daemon && pluginVersion !== daemon) {
      return "Version " + pluginVersion + " (fivebarsd " + daemon + ")"
    }
    const shown = pluginVersion || daemon
    return shown ? "Version " + shown : ""
  }

  SignalBars {
    Layout.alignment: Qt.AlignHCenter
    active: 5
    activeColor: SettingsModel.goodColor(Commons.Color.popups.background.hslLightness > 0.5)
    barWidth: Commons.Style.space(6)
    barHeight: Commons.Style.space(32)
    spacing: Commons.Style.space(3)
  }

  ColumnLayout {
    Layout.fillWidth: true
    spacing: Commons.Style.space(2)

    ModalWindow.Label {
      Layout.fillWidth: true
      horizontalAlignment: Text.AlignHCenter
      text: "Fivebars"
      font.pixelSize: Commons.Style.font.heading
      font.bold: true
    }

    ModalWindow.Caption {
      Layout.fillWidth: true
      visible: root.versionLabel !== ""
      horizontalAlignment: Text.AlignHCenter
      text: root.versionLabel
    }
  }

  ModalWindow.Label {
    Layout.fillWidth: true
    horizontalAlignment: Text.AlignHCenter
    wrapMode: Text.Wrap
    text: "Keeps an eye on your internet connection from the bar."
  }

  Ui.Button {
    Layout.alignment: Qt.AlignHCenter
    focusable: true
    foreground: Commons.Color.accent
    text: root.website
    onClicked: {
      Qt.openUrlExternally(root.website)
      root.dismiss()
    }
  }

  Ui.Button {
    Layout.alignment: Qt.AlignHCenter
    bordered: true
    focusable: true
    foreground: Commons.Color.popups.text
    text: "Close"
    onClicked: root.dismiss()
  }
}
