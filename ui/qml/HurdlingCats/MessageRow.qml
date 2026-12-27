import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

Rectangle {
    id: root

    required property var store
    required property string key
    required property string json
    readonly property var message: JSON.parse(json)
    readonly property var body: message.body
    readonly property bool notice: body.type === "notice"

    signal replyRequested(var message)
    signal editRequested(var message)
    signal deleteRequested(string key)
    signal quoteClicked(string key)

    function may(what) {
        return message.can.indexOf(what) >= 0
    }

    function react(emoji, on) {
        store.act({ type: "react", key: key, emoji: emoji, on: on }, "Could not react")
    }

    objectName: "message:" + key
    height: column.implicitHeight + Theme.spacing.small * 2
    radius: Theme.spacing.radiusLarge
    color: message.sender.me && !notice ? Theme.palette.surfaceRecessed : "transparent"

    HoverHandler { id: hover }

    ColumnLayout {
        id: column
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: Theme.spacing.small
        spacing: 3

        LogosText {
            visible: root.notice
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            text: root.notice ? Logic.clean(root.body.value) : ""
        }

        // Names are chosen by their owners, so the address is always beside them.
        RowLayout {
            visible: !root.notice
            Layout.fillWidth: true
            spacing: Theme.spacing.small
            LogosText {
                Layout.maximumWidth: column.width * 0.4
                text: root.message.sender.me ? "You" : Logic.clean(root.message.sender.name || root.message.sender.address)
                elide: Text.ElideRight
                font.weight: Theme.typography.weightBold
                font.pixelSize: Theme.typography.secondaryText
                color: root.message.sender.me ? Theme.palette.accentOrange : Theme.palette.text
            }
            LogosText {
                Layout.fillWidth: true
                // Shown once when there is no name to tell it apart from.
                text: root.message.sender.me || root.message.sender.name
                      ? Logic.clean(root.message.sender.address) : ""
                elide: Text.ElideMiddle
                color: Theme.palette.textTertiary
                font.pixelSize: 11
            }
            LogosText {
                text: Logic.time(root.message.timestamp_ms, Date.now())
                color: Theme.palette.textTertiary
                font.pixelSize: 11
            }
        }

        Rectangle {
            objectName: "quote"
            visible: !!root.message.reply_to
            Layout.fillWidth: true
            implicitHeight: quote.implicitHeight + 6
            color: Theme.palette.backgroundMuted
            radius: Theme.spacing.radiusSmall
            Rectangle {
                width: 3
                height: parent.height
                color: Theme.palette.accentOrange
            }
            LogosText {
                id: quote
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                anchors.leftMargin: 10
                anchors.rightMargin: 6
                elide: Text.ElideRight
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                text: {
                    var q = root.message.reply_to
                    if (!q)
                        return ""
                    if (!q.preview && !q.sender)
                        return "Reply to a message that is not available"
                    return Logic.clean(q.sender || "Unknown sender") + ": " + Logic.clean(q.preview || "not available")
                }
            }
            TapHandler {
                onTapped: if (root.message.reply_to && root.message.reply_to.key)
                              root.quoteClicked(root.message.reply_to.key)
            }
        }

        // Formatted text is shown as its plain form. Nothing from the network is rich text or a link.
        TextEdit {
            objectName: "text"
            visible: root.body.type === "text"
            Layout.fillWidth: true
            text: visible ? Logic.cut(root.body.value.plain) : ""
            textFormat: TextEdit.PlainText
            wrapMode: TextEdit.Wrap
            readOnly: true
            selectByMouse: true
            persistentSelection: false
            color: Theme.palette.text
            selectionColor: Theme.palette.primaryPressed
            font.family: Theme.typography.publicSans
            font.pixelSize: Theme.typography.primaryText
        }

        LogosText {
            objectName: "bodyNote"
            visible: !root.notice && root.body.type !== "text"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font.italic: true
            color: Theme.palette.textSecondary
            text: visible ? Logic.cut(Logic.bodyNote(root.body)) : ""
        }

        Flow {
            visible: root.message.reactions.length > 0
            Layout.fillWidth: true
            spacing: Theme.spacing.tiny
            Repeater {
                model: root.message.reactions
                Rectangle {
                    required property var modelData
                    objectName: "reaction"
                    width: reaction.implicitWidth + 14
                    height: reaction.implicitHeight + 4
                    radius: height / 2
                    color: modelData.mine ? Theme.colors.getColor(Theme.palette.accentOrange, 0.25)
                                          : Theme.palette.surface
                    border.width: modelData.mine ? 1 : 0
                    border.color: Theme.palette.accentOrange
                    LogosText {
                        id: reaction
                        anchors.centerIn: parent
                        text: Logic.clean(modelData.emoji).slice(0, 16) + " " + modelData.count
                        font.pixelSize: Theme.typography.secondaryText
                    }
                    TapHandler {
                        enabled: root.may("react")
                        onTapped: root.react(modelData.emoji, !modelData.mine)
                    }
                }
            }
        }

        RowLayout {
            visible: !root.notice && (root.message.edited || !!root.message.sent)
            spacing: Theme.spacing.small
            LogosText {
                visible: root.message.edited
                text: "edited"
                color: Theme.palette.textTertiary
                font.pixelSize: 11
            }
            LogosText {
                objectName: "sentState"
                visible: !!root.message.sent
                text: Logic.sentLabel(root.message.sent)
                color: root.message.sent && root.message.sent.type === "failed" ? Theme.palette.error
                                                                                : Theme.palette.textTertiary
                font.pixelSize: 11
            }
            LogosButton {
                objectName: "retry"
                visible: !!root.message.sent && root.message.sent.type === "failed" && root.message.sent.value.retry
                text: "Retry"
                compact: true
                onClicked: root.store.act({ type: "retry", key: root.key }, "Could not retry")
            }
        }
    }

    // Over the row, so that showing it moves nothing.
    Rectangle {
        visible: (hover.hovered || emojiMenu.opened) && root.message.can.length > 0
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: 2
        width: actions.implicitWidth + 4
        height: actions.implicitHeight + 4
        radius: Theme.spacing.radiusLarge
        color: Theme.palette.surfaceRaised
        border.width: 1
        border.color: Theme.palette.border

        Row {
            id: actions
            anchors.centerIn: parent
            spacing: 2
            LogosButton {
                objectName: "reply"
                visible: root.may("reply")
                text: "Reply"
                compact: true
                onClicked: root.replyRequested(root.message)
            }
            LogosButton {
                id: reactButton
                objectName: "react"
                visible: root.may("react")
                text: "React"
                compact: true
                onClicked: emojiMenu.popup(reactButton, 0, reactButton.height)
            }
            LogosButton {
                objectName: "edit"
                visible: root.may("edit") && root.body.type === "text"
                text: "Edit"
                compact: true
                onClicked: root.editRequested(root.message)
            }
            LogosButton {
                objectName: "delete"
                visible: root.may("delete")
                text: "Delete"
                compact: true
                onClicked: root.deleteRequested(root.key)
            }
        }
    }

    LogosMenu {
        id: emojiMenu
        Repeater {
            model: ["👍", "❤️", "😂", "🎉", "👋"]
            LogosMenuItem {
                required property string modelData
                text: modelData
                onTriggered: root.react(modelData, true)
            }
        }
    }
}
