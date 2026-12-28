import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// A chat in the list: who and when, then one line of what matters most now.
Item {
    id: root

    required property var row

    implicitHeight: Theme.touch ? 52 : 44

    ColumnLayout {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.leftMargin: Theme.spacing.medium
        anchors.rightMargin: Theme.spacing.medium
        spacing: 1

        RowLayout {
            Layout.fillWidth: true
            spacing: 6
            LogosText {
                objectName: "rowTitle"
                Layout.fillWidth: true
                Layout.maximumWidth: implicitWidth + 1
                text: root.row.title
                elide: Text.ElideRight
                font.weight: root.row.bold ? Theme.typography.weightBold : Theme.typography.weightRegular
            }
            LogosText {
                objectName: "rowExtra"
                visible: text !== ""
                Layout.fillWidth: true
                Layout.maximumWidth: implicitWidth + 1
                text: root.row.extra
                elide: Text.ElideRight
                color: Theme.palette.textTertiary
                font.pixelSize: 11
            }
            LogosIcon {
                visible: root.row.pinned
                Layout.preferredWidth: 12
                Layout.preferredHeight: 12
                source: Icons.pin
                color: Theme.palette.textTertiary
            }
            LogosIcon {
                visible: root.row.muted
                Layout.preferredWidth: 12
                Layout.preferredHeight: 12
                source: Icons.mute
                color: Theme.palette.textTertiary
            }
            Item { Layout.fillWidth: true; Layout.minimumWidth: 0 }
            LogosText {
                text: root.row.time
                color: Theme.palette.textTertiary
                font.pixelSize: 11
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 18
            spacing: 6
            LogosText {
                objectName: "rowLine"
                Layout.fillWidth: true
                text: root.row.line
                elide: Text.ElideRight
                color: root.row.failed ? Theme.palette.error : Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
            }
            CountBadge { objectName: "rowBadge"; badge: root.row.badge }
        }
    }
}
