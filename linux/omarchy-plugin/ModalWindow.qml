import QtQuick
import QtQuick.Layouts
import Quickshell.Wayland
import qs.Commons as Commons
import qs.Ui as Ui

Ui.OverlayWindow {
  id: root

  property real cardWidth: Commons.Style.space(440)
  property bool escapeDismisses: true
  default property alias content: body.data

  signal dismissed()

  function dismiss() {
    endEdit()
    dismissed()
  }

  function endEdit() {
    card.forceActiveFocus()
  }

  component Label: Text {
    textFormat: Text.PlainText
    color: Commons.Color.popups.text
    font.family: Commons.Style.font.family
    font.pixelSize: Commons.Style.font.body
    font.features: { "tnum": 1 }
  }

  component Caption: Label {
    color: Commons.Util.alpha(Commons.Color.popups.text, 0.65)
    font.pixelSize: Commons.Style.font.bodySmall
    wrapMode: Text.Wrap
  }

  shown: true
  WlrLayershell.namespace: "fivebars"

  Rectangle {
    anchors.fill: parent
    color: Commons.Util.alpha(Commons.Color.background, 0.7)

    MouseArea {
      anchors.fill: parent
      onClicked: root.dismiss()
    }
  }

  Ui.BorderSurface {
    id: card

    anchors.centerIn: parent
    width: Math.min(parent.width - Commons.Style.space(32), root.cardWidth)
    height: Math.min(parent.height - Commons.Style.space(32),
      body.implicitHeight + contentTopInset + contentBottomInset)
    padding: Commons.Style.spacing.panelPadding
    radius: Commons.Style.cornerRadius
    color: Commons.Color.popups.background
    borderSpec: Commons.Border.surfaceSpec(
      "popups", "border", Commons.Color.popups.border, Math.max(1, Commons.Style.space(2)))

    focus: true
    Keys.onEscapePressed: event => {
      event.accepted = root.escapeDismisses
      if (root.escapeDismisses) root.dismiss()
    }

    MouseArea {
      anchors.fill: parent
      onClicked: root.endEdit()
    }

    Flickable {
      anchors.fill: parent
      anchors.topMargin: card.contentTopInset
      anchors.rightMargin: card.contentRightInset
      anchors.bottomMargin: card.contentBottomInset
      anchors.leftMargin: card.contentLeftInset
      contentWidth: width
      contentHeight: body.implicitHeight
      interactive: contentHeight > height
      clip: interactive
      boundsBehavior: Flickable.StopAtBounds

      ColumnLayout {
        id: body

        width: parent.width
        spacing: Commons.Style.spacing.panelGap
      }
    }
  }
}
