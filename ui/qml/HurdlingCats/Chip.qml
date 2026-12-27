import QtQuick

import Logos.Theme
import Logos.Controls

// A short label. Its text may come from the network, so it is plain and elided.
Rectangle {
    property alias text: label.text
    property color tone: Theme.palette.textSecondary

    implicitWidth: Math.min(label.implicitWidth, 160) + Theme.spacing.small * 2
    implicitHeight: label.implicitHeight + 2
    radius: Theme.spacing.radiusSmall
    color: "transparent"
    border.width: 1
    border.color: Theme.colors.getColor(tone, 0.5)

    LogosText {
        id: label
        anchors.fill: parent
        anchors.leftMargin: Theme.spacing.small
        anchors.rightMargin: Theme.spacing.small
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        color: parent.tone
        font.pixelSize: 11
    }
}
