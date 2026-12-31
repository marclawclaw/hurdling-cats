import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// A thin line under the header: what is wrong or new here, and perhaps what to do about it.
Rectangle {
    id: root

    property string text: ""
    property string action: ""
    property int margin: Theme.spacing.large
    // "info", "warning" or "error".
    property string severity: "info"
    readonly property color tone: severity === "error" ? Theme.palette.error
                                : severity === "warning" ? Theme.palette.warning : Theme.palette.info

    signal activated()

    implicitHeight: Math.max(28, row.implicitHeight + Theme.spacing.small)
    color: Qt.tint(Theme.palette.surfaceRecessed, Theme.colors.getColor(tone, 0.08))

    RowLayout {
        id: row
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.leftMargin: root.margin
        anchors.rightMargin: root.margin
        spacing: Theme.spacing.medium
        Glyph {
            name: root.severity === "info" ? "info" : "warning"
            size: 14
            color: root.tone
            Layout.rightMargin: -4
        }
        LogosText {
            Layout.fillWidth: true
            Layout.maximumWidth: implicitWidth + 1
            text: root.text
            wrapMode: Text.Wrap
            color: root.severity === "info" ? Theme.palette.textSecondary : root.tone
            font.pixelSize: Theme.typography.secondaryText
        }
        LogosLink {
            visible: root.action !== ""
            text: root.action
            labelItem.font.pixelSize: Theme.typography.secondaryText
            onActivated: root.activated()
        }
        Item { Layout.fillWidth: true }
    }
}
