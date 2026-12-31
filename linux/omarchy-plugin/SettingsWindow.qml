pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import qs.Commons as Commons
import qs.Ui as Ui
import "SettingsModel.js" as SettingsModel

ModalWindow {
  id: root

  required property BarWidget widget
  property bool focusHost: false
  readonly property var config: widget.config
  readonly property color foreground: Commons.Color.popups.text

  readonly property string address: FivebarsService.addressLineFor(config.hostname)

  function commitHost() {
    const hostname = hostField.text.trim()
    if (hostname && hostname !== config.hostname) widget.persistSettings({ hostname: hostname })
    hostField.text = config.hostname
  }

  escapeDismisses: !displayDropdown.popupOpen && !lossDropdown.popupOpen
  onDismissed: widget.closeModal()
  onConfigChanged: if (!hostField.activeFocus) hostField.text = config.hostname

  Component.onCompleted: {
    hostField.text = config.hostname
    if (!focusHost) return
    hostField.forceActiveFocus()
    hostField.selectAll()
  }

  component Section: ColumnLayout {
    Layout.fillWidth: true
    spacing: Commons.Style.space(6)
  }

  component Setting: RowLayout {
    id: setting

    property string label: ""

    Layout.fillWidth: true
    spacing: Commons.Style.space(8)

    ModalWindow.Label {
      Layout.fillWidth: true
      text: setting.label
      elide: Text.ElideRight
    }
  }

  component Help: ModalWindow.Caption {
    Layout.fillWidth: true
  }

  component Choice: Ui.Dropdown {
    id: choice

    property string selected: ""

    showLabel: false

    // The dropdown assigns its value on a pick, which would end a plain binding.
    Binding {
      target: choice
      property: "value"
      value: choice.selected
    }
  }

  RowLayout {
    Layout.fillWidth: true

    ModalWindow.Label {
      Layout.fillWidth: true
      text: "Fivebars Settings"
      font.pixelSize: Commons.Style.font.title
      font.bold: true
    }

    Ui.Button {
      foreground: root.foreground
      text: "✕"
      onClicked: root.dismiss()
    }
  }

  Section {
    Setting {
      label: "Host to Ping"

      Ui.TextField {
        id: hostField

        Layout.preferredWidth: Commons.Style.spacing.dropdownWidth
        foreground: root.foreground
        onEditingFinished: root.commitHost()
      }
    }

    RowLayout {
      Layout.fillWidth: true
      visible: root.address !== ""
      spacing: Commons.Style.space(8)

      ModalWindow.Caption {
        text: "Address"
      }

      ModalWindow.Caption {
        Layout.fillWidth: true
        horizontalAlignment: Text.AlignRight
        text: root.address
      }
    }

    Help {
      text: "Fivebars constantly pings this host to measure the quality of your internet connection. "
        + "The bars show signal strength based on recent latency and packet loss."
    }
  }

  Section {
    Setting {
      label: "Ping Every"

      Ui.NumberField {
        id: intervalField

        from: 1
        to: 60
        stepSize: 1
        foreground: root.foreground
        value: root.config.pingIntervalSecs
        // The spin box reads blank text as 0, which it clamps to 1.
        field.valueFromText: text => SettingsModel.parseInterval(text, root.config.pingIntervalSecs)
        onModified: value => root.widget.persistSettings({ pingIntervalSecs: value })
      }

      ModalWindow.Label {
        text: "s"
      }
    }

    Help {
      text: "1 to 60 seconds. Slower intervals send less traffic and use less battery, "
        + "but the bars react more slowly."
    }
  }

  Section {
    Setting {
      label: "Slow Ping Threshold"

      Ui.PanelSlider {
        id: thresholdSlider

        Layout.preferredWidth: Commons.Style.space(170)
        bar: root.widget.bar
        trackColor: Commons.Style.selectedFillFor(root.foreground, Commons.Color.accent)
        fillColor: root.foreground
        knobColor: root.foreground
        minimum: SettingsModel.thresholdToSlider(50)
        maximum: SettingsModel.thresholdToSlider(2000)
        step: 0.05
        value: SettingsModel.thresholdToSlider(root.config.slowPingThresholdMs)
        onReleased: value => root.widget.persistSettings({
          slowPingThresholdMs: SettingsModel.sliderToThreshold(value)
        })
      }

      ModalWindow.Label {
        Layout.preferredWidth: Commons.Style.space(62)
        horizontalAlignment: Text.AlignRight
        text: (thresholdSlider.dragging
          ? SettingsModel.sliderToThreshold(thresholdSlider.liveValue)
          : root.config.slowPingThresholdMs) + " ms"
      }
    }

    Help {
      text: "Pings faster than the threshold count as perfect. Slower pings lower the signal "
        + "strength until it reaches zero at threshold + 900 ms."
    }
  }

  Section {
    Setting {
      label: "Display"

      Choice {
        id: displayDropdown

        options: SettingsModel.DISPLAY_OPTIONS
        selected: root.config.display
        onChanged: value => root.widget.persistSettings({ display: value })
      }
    }

    Setting {
      label: "Packet Loss Text"

      Choice {
        id: lossDropdown

        options: SettingsModel.LOSS_MODE_OPTIONS
        selected: root.config.lossMode
        onChanged: value => root.widget.persistSettings({ lossMode: value })
      }
    }

    Item {
      id: alerts

      function toggle() {
        root.widget.persistSettings({ notifications: !root.config.notifications })
      }

      Layout.fillWidth: true
      implicitHeight: Commons.Style.spacing.controlHeight
      activeFocusOnTab: true
      Keys.onSpacePressed: toggle()
      Keys.onReturnPressed: toggle()
      Keys.onEnterPressed: toggle()

      Setting {
        anchors.fill: parent
        label: "Connection Up/Down Alerts"

        Ui.ToggleSwitch {
          Layout.rightMargin: -cursorPad
          interactive: false
          cursorRing: true
          cursorPad: Commons.Style.space(3)
          hasCursor: alertsMouse.containsMouse || alerts.activeFocus
          foreground: root.foreground
          checked: root.config.notifications
        }
      }

      MouseArea {
        id: alertsMouse

        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: alerts.toggle()
      }
    }
  }

  Ui.PanelSeparator {
    Layout.fillWidth: true
    foreground: root.foreground
  }

  Ui.Button {
    Layout.alignment: Qt.AlignRight
    bordered: true
    focusable: true
    foreground: root.foreground
    text: "Restore Default Settings"
    onClicked: root.widget.restoreDefaultSettings()
  }
}
