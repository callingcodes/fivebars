import QtQuick
import qs.Commons as Commons
import qs.Ui as Ui
import "SettingsModel.js" as SettingsModel

Ui.BarWidget {
  id: root

  moduleName: "com.callingcodes.fivebars"
  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  readonly property var config: SettingsModel.normalizeSettings(settings)
  readonly property bool isDown: FivebarsService.status === "down"
  readonly property color foreground: isDown
    ? (bar?.urgent ?? Commons.Color.urgent)
    : (bar?.barForeground ?? Commons.Color.foreground)

  property bool popupOpen: false
  property var activeModal: null

  // The bar and the popup close the panel through this name.
  function close() {
    popupOpen = false
  }

  function openSettings(focusHost) {
    popupOpen = false
    activeModal = { kind: "settings", focusHost: !!focusHost }
  }

  function openAbout() {
    popupOpen = false
    activeModal = { kind: "about" }
  }

  function closeModal() {
    activeModal = null
  }

  function applyEntry(entry) {
    settings = entry
    bar?.shell?.updateEntryInline?.(moduleName, entry)
  }

  function persistSettings(patch) {
    applyEntry(SettingsModel.mergeEntry(settings, moduleName, patch))
  }

  function restoreDefaultSettings() {
    applyEntry(SettingsModel.restoreDefaultsEntry(settings, moduleName))
  }

  function applySettings() {
    FivebarsService.daemonPath = config.daemonPath
    FivebarsService.applyConfig(SettingsModel.buildDaemonConfig(config))
  }

  onPopupOpenChanged: if (popupOpen) closeModal()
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
        visible: root.config.display !== "textOnly"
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
        visible: root.config.display !== "iconOnly"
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
          text: ["88ms" + lossSuffix, "8.8s" + lossSuffix].join("\n")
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
    onOpenSettingsRequested: focusHost => root.openSettings(focusHost)
    onOpenAboutRequested: root.openAbout()
  }

  // Loaded by URL, because Omarchy 4.0 has no Ui.OverlayWindow: there these windows fail to load,
  // and the widget still works.
  Loader {
    readonly property url window: ({
      settings: Qt.resolvedUrl("SettingsWindow.qml"),
      about: Qt.resolvedUrl("AboutWindow.qml")
    })[root.activeModal?.kind ?? ""] ?? ""

    onWindowChanged: {
      if (window.toString() === "") {
        setSource("")
        return
      }
      const props = root.activeModal?.kind === "settings"
        ? { widget: root, focusHost: root.activeModal.focusHost }
        : { widget: root }
      setSource(window, props)
    }
    onStatusChanged: if (status === Loader.Error) Qt.callLater(root.closeModal)
  }
}
