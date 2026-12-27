import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

Rectangle {
    id: root

    required property var store

    color: Theme.palette.backgroundInset

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: Theme.spacing.medium
        spacing: Theme.spacing.small

        RowLayout {
            LogosText {
                Layout.fillWidth: true
                text: "Members (" + root.store.members.length + ")"
                font.weight: Theme.typography.weightBold
            }
            LogosButton {
                text: "Close"
                compact: true
                onClicked: root.store.membersWanted = false
            }
        }

        ListView {
            objectName: "memberList"
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            spacing: Theme.spacing.small
            model: root.store.members
            delegate: Column {
                id: member
                required property var modelData
                width: ListView.view.width
                LogosText {
                    width: parent.width
                    elide: Text.ElideRight
                    text: Logic.clean(member.modelData.name || member.modelData.address)
                          + (member.modelData.me ? " (you)" : "")
                }
                LogosText {
                    width: parent.width
                    wrapMode: Text.WrapAnywhere
                    color: Theme.palette.textTertiary
                    font.pixelSize: 11
                    text: Logic.clean(member.modelData.address)
                }
            }
        }
    }
}
