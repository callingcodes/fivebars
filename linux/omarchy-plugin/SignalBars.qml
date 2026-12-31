pragma ComponentBehavior: Bound

import QtQuick

Row {
  id: root

  property int active: 0
  property color activeColor: "white"
  property color inactiveColor: Qt.alpha(activeColor, 0.3)
  property int barWidth: 3
  property int barHeight: 14

  readonly property int levels: 5

  spacing: 1

  Repeater {
    model: root.levels

    Rectangle {
      required property int index

      anchors.bottom: parent?.bottom
      width: root.barWidth
      height: Math.round(root.barHeight * (index + 1) / root.levels)
      radius: root.barWidth / 4
      color: index < root.active ? root.activeColor : root.inactiveColor
    }
  }
}
