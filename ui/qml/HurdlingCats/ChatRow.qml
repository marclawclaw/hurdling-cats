import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// A chat in the list: who and when, then one line of what matters most now. Or a message that was found in it, where
// that line has `pieces`, with what was found in bold.
Item {
    id: root

    required property var row
    property var protocol: null
    readonly property var look: ({
        failed: { icon: "warning", color: Theme.palette.error },
        draft: { icon: "edit", color: Theme.palette.info },
        invited: { icon: "mail", color: Theme.palette.accentOrange },
        ended: { icon: "archive", color: Theme.palette.textTertiary },
        file: { icon: "clip", color: Theme.palette.textTertiary }
    })[row.mark] || null

    implicitHeight: Theme.touch ? 52 : 44

    Avatar {
        id: avatar
        objectName: "rowAvatar"
        anchors.left: parent.left
        anchors.leftMargin: Theme.spacing.medium
        anchors.verticalCenter: parent.verticalCenter
        face: root.row.face
        protocol: root.protocol
    }

    ColumnLayout {
        anchors.left: avatar.right
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.leftMargin: 10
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
            VerifiedMark { objectName: "rowVerified"; visible: !!root.row.verified }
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
            Loader {
                active: !!root.look
                visible: active
                sourceComponent: Glyph {
                    objectName: "rowMark"
                    name: root.look ? root.look.icon : ""
                    color: root.look ? root.look.color : "transparent"
                }
            }
            LogosText {
                objectName: "rowLine"
                Layout.fillWidth: true
                text: root.row.pieces ? Logic.marked(root.row.pieces) : root.row.line
                textFormat: root.row.pieces ? Text.StyledText : Text.PlainText
                elide: Text.ElideRight
                color: root.row.mark === "failed" ? Theme.palette.error : Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
            }
            CountBadge { objectName: "rowBadge"; badge: root.row.badge }
        }
    }
}
