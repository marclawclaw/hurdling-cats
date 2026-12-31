import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// The threads of the open chat, the latest active first.
ListView {
    id: root

    required property var store

    objectName: "threadsList"
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    model: store.threads
    LogosScrollBar.vertical: LogosScrollBar {}

    delegate: LogosAbstractButton {
        id: entry
        required property var modelData
        readonly property bool unread: modelData.thread.unread > 0
        readonly property string module: root.store.selected ? root.store.selected.module : ""
        readonly property var face: Logic.personFace(modelData.sender, module, root.store.names)
        objectName: "threadEntry"
        width: ListView.view.width
        implicitHeight: lines.implicitHeight + Theme.spacing.medium * 2
        Accessible.name: Logic.preview(modelData.body)
        onClicked: root.store.openThread(modelData)
        background: Rectangle {
            color: entry.hovered ? Theme.palette.overlayLight : "transparent"
            border.width: entry.visualFocus ? Theme.size.focusWidth : 0
            border.color: Theme.palette.focus
            Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.palette.borderSubtle }
        }
        contentItem: Item {
            ColumnLayout {
                id: lines
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                anchors.leftMargin: Theme.spacing.large
                anchors.rightMargin: Theme.spacing.large
                spacing: 3
                RowLayout {
                    spacing: 6
                    Avatar { face: entry.face; size: 20 }
                    LogosText {
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        color: Tints.of(entry.face.tint)
                        font.pixelSize: Theme.typography.secondaryText
                        text: Logic.person(entry.modelData.sender, entry.module, root.store.names).name
                    }
                }
                LogosText {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                    text: Logic.preview(entry.modelData.body)
                }
                RowLayout {
                    LogosText {
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        text: Logic.threadLine(entry.modelData.thread, root.store.now)
                    }
                    LogosText {
                        visible: entry.unread
                        font.pixelSize: Theme.typography.secondaryText
                        font.weight: Theme.typography.weightBold
                        text: Logic.count(entry.modelData.thread.unread) + " new"
                    }
                }
            }
        }
    }

    Column {
        anchors.centerIn: parent
        visible: root.count === 0
        spacing: Theme.spacing.small
        Glyph {
            anchors.horizontalCenter: parent.horizontalCenter
            name: "thread"
            size: 24
            color: Theme.palette.textSecondary
        }
        LogosText {
            text: "No threads"
            color: Theme.palette.textSecondary
        }
    }
}
