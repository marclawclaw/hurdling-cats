import QtQuick

import Logos.Theme
import Logos.Controls

// A number, a dot or a thread mark at the end of a row: see Logic.badge.
Item {
    id: root

    required property var badge
    readonly property string tone: badge.tone
    readonly property bool dot: tone === "dot"

    visible: tone !== ""
    implicitWidth: dot ? 8 : Math.max(18, line.implicitWidth + 10)
    implicitHeight: 18

    Rectangle {
        anchors.centerIn: parent
        width: parent.width
        height: root.dot ? 8 : 18
        radius: height / 2
        color: root.dot || root.tone === "orange" ? Theme.palette.accentOrangeDeep : Theme.palette.surfaceContrast
    }
    Row {
        id: line
        anchors.centerIn: parent
        spacing: 3
        LogosIcon {
            visible: root.tone === "thread"
            anchors.verticalCenter: parent.verticalCenter
            width: 11
            height: 11
            source: Icons.thread
        }
        LogosText {
            objectName: "badgeText"
            visible: text !== ""
            text: root.badge.text
            font.pixelSize: 11
            font.weight: Theme.typography.weightBold
        }
    }
}
