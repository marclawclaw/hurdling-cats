import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

Item {
    id: root

    required property var store
    property bool narrow: false
    readonly property var listed: store.current
    readonly property var chat: listed ? listed.conversation : null
    readonly property var adapter: store.selected ? store.adapter(store.selected.module) : null
    readonly property bool running: !!adapter && adapter.state === "running"
    readonly property string state_: chat ? chat.state.type : ""

    // What lies before the first message shown.
    readonly property string olderNote:
        !store.windowLoaded ? (running && !store.windowError ? "Loading..." : "")
        : store.older === "gone" ? "Older messages are no longer available."
        : store.older === "start" ? "Start of the chat"
        : "Loading older messages..."

    // The open chat as last listed: an adapter that stops takes its chats off the list, and what
    // is on screen keeps its name and who can read it.
    property var known: null
    onListedChanged: if (listed) known = { key: store.selectedKey, listed: listed }
    readonly property var titled: listed ? listed : known && known.key === store.selectedKey ? known.listed : null

    signal menuRequested(var listed, var item)
    signal deleteRequested(string key)

    LogosText {
        anchors.centerIn: parent
        visible: !root.store.selected
        text: "Select a chat"
        color: Theme.palette.textSecondary
    }

    ColumnLayout {
        anchors.fill: parent
        visible: !!root.store.selected
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.medium
            spacing: Theme.spacing.small

            LogosButton {
                objectName: "backButton"
                visible: root.narrow
                text: "Back"
                compact: true
                onClicked: root.store.open(null)
            }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2
                LogosText {
                    objectName: "chatTitle"
                    Layout.fillWidth: true
                    text: root.titled ? Logic.title(root.titled)
                                      : Logic.clean(root.store.selected ? root.store.selected.conversation : "")
                    elide: Text.ElideRight
                    font.pixelSize: 16
                    font.weight: Theme.typography.weightBold
                }
                // Who can read this chat stays in sight.
                LogosText {
                    objectName: "security"
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    text: {
                        var parts = [root.adapter ? Logic.clean(root.adapter.info.protocol) : ""]
                        if (root.titled)
                            parts.push(Logic.clean(root.titled.conversation.security))
                        if (root.titled && root.titled.mark.name)
                            parts.push("its own name: " + Logic.clean(root.titled.conversation.name))
                        return parts.join("  ·  ")
                    }
                }
            }
            LogosButton {
                objectName: "membersButton"
                text: "Members"
                compact: true
                enabled: !!root.chat
                onClicked: root.store.membersWanted = !root.store.membersWanted
            }
            LogosButton {
                id: more
                objectName: "moreButton"
                text: "More"
                compact: true
                enabled: !!root.listed
                onClicked: root.menuRequested(root.listed, more)
            }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 1
            color: Theme.palette.borderSubtle
        }

        LogosNotice {
            objectName: "stoppedNotice"
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.small
            visible: !!root.adapter && !root.running
            severity: LogosNotice.Warning
            title: root.adapter && root.adapter.state === "incompatible"
                   ? "This chat's adapter speaks another version of the contract. Update it or Hurdling Cats."
                   : "This chat's adapter is not running."
            actions: [
                LogosButton {
                    text: "Reconnect"
                    compact: true
                    visible: !!root.adapter && root.adapter.state === "not_running"
                    enabled: !root.store.reconnect
                    onClicked: root.store.startReconnect()
                }
            ]
        }

        LogosNotice {
            objectName: "windowError"
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.small
            visible: root.running && root.store.windowError !== ""
            severity: LogosNotice.Error
            title: "Could not read the messages"
            message: Logic.clean(root.store.windowError)
            actions: [
                LogosButton {
                    text: "Try again"
                    compact: true
                    onClicked: root.store.refreshWindow()
                }
            ]
        }

        ListView {
            id: list
            objectName: "messageList"
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.leftMargin: Theme.spacing.small
            Layout.rightMargin: Theme.spacing.small
            clip: true
            spacing: 2
            // Index 0 is the newest, at the bottom, so loading older ones moves nothing.
            verticalLayoutDirection: ListView.BottomToTop
            boundsBehavior: Flickable.StopAtBounds
            model: root.store.messages
            cacheBuffer: 600
            LogosScrollBar.vertical: LogosScrollBar { id: bar }

            // Stays on the newest message until the person scrolls away: rows get their height
            // late, and ListView alone drifts off the end when they do.
            property bool stick: true
            onStickChanged: root.store.atBottom = stick

            function moved() {
                stick = atYEnd || contentHeight <= height
            }
            function settle() {
                if (stick && !moving)
                    positionViewAtBeginning()
                // Near the top, or with room to spare, ask for more.
                if (visible && count && (contentHeight <= height || (!stick && contentY - originY < 200)))
                    root.store.loadOlder()
            }
            onContentYChanged: {
                if (moving || bar.pressed)
                    moved()
                if (!stick)
                    Qt.callLater(settle)
            }
            onMovementEnded: moved()
            onContentHeightChanged: Qt.callLater(settle)
            onHeightChanged: Qt.callLater(settle)

            Connections {
                target: root.store
                function onSelectedKeyChanged() { list.stick = true }
            }

            delegate: MessageRow {
                width: ListView.view.width
                store: root.store
                onDeleteRequested: function (key) { root.deleteRequested(key) }
                onQuoteClicked: function (key) {
                    for (var i = 0; i < list.count; ++i)
                        if (root.store.messages.get(i).key === key) {
                            list.stick = false
                            return list.positionViewAtIndex(i, ListView.Center)
                        }
                }
                onReplyRequested: function (message) { composer.reply(message) }
                onEditRequested: function (message) { composer.edit(message) }
            }

            // At the bottom: what we sent and the adapter has not shown yet.
            header: Column {
                width: list.width
                spacing: 2
                Repeater {
                    model: root.store.pendingSends
                    delegate: Rectangle {
                        id: pending
                        required property var modelData
                        readonly property bool failed: modelData.state === "failed"
                        objectName: "pending"
                        width: list.width
                        height: pendingColumn.implicitHeight + Theme.spacing.small * 2
                        radius: Theme.spacing.radiusLarge
                        color: Theme.palette.surfaceRecessed
                        ColumnLayout {
                            id: pendingColumn
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.margins: Theme.spacing.small
                            LogosText {
                                Layout.fillWidth: true
                                text: Logic.cut(pending.modelData.text)
                                wrapMode: Text.Wrap
                                color: Theme.palette.textSecondary
                            }
                            LogosText {
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                                font.pixelSize: 11
                                color: pending.failed ? Theme.palette.error : Theme.palette.textSecondary
                                text: pending.failed
                                      ? pending.modelData.note + (root.store.mayDuplicate(pending.modelData)
                                            ? " The adapter restarted since, so sending again may repeat it." : "")
                                      : pending.modelData.state === "waiting" ? "No answer yet, trying again..." : "Sending..."
                            }
                            RowLayout {
                                visible: pending.failed
                                LogosButton {
                                    objectName: "sendAgain"
                                    text: "Send again"
                                    compact: true
                                    onClicked: root.store.sendAgain(pending.modelData)
                                }
                                LogosButton {
                                    text: "Discard"
                                    compact: true
                                    onClicked: root.store.discard(pending.modelData)
                                }
                            }
                        }
                    }
                }
            }

            // ListView leaves the footer where the last chat had it when there is nothing to show.
            LogosText {
                objectName: "noMessages"
                parent: list
                anchors.centerIn: parent
                width: parent.width - Theme.spacing.large
                visible: list.count === 0
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                color: Theme.palette.textSecondary
                text: root.store.windowLoaded && root.store.older !== "gone" ? "No messages yet" : root.olderNote
            }

            // At the top: what lies before the first message.
            footer: Item {
                visible: list.count > 0
                width: list.width
                height: olderText.implicitHeight + Theme.spacing.large
                LogosText {
                    id: olderText
                    objectName: "olderText"
                    anchors.centerIn: parent
                    width: parent.width - Theme.spacing.large
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    text: root.olderNote
                }
            }
        }

        LogosText {
            objectName: "readOnly"
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.medium
            visible: root.state_ === "read_only"
            wrapMode: Text.Wrap
            horizontalAlignment: Text.AlignHCenter
            color: Theme.palette.textSecondary
            text: root.state_ === "read_only" ? "You can only read this chat: " + Logic.clean(root.chat.state.value) : ""
        }

        RowLayout {
            Layout.alignment: Qt.AlignHCenter
            Layout.margins: Theme.spacing.medium
            visible: root.state_ === "invited"
            LogosText {
                text: "You are invited to this chat."
                color: Theme.palette.textSecondary
            }
            LogosButton {
                text: "Accept"
                compact: true
                variant: LogosButton.Variant.Primary
                enabled: !root.store.waiting[root.store.selectedKey]
                onClicked: root.store.accept(root.store.selected)
            }
            LogosButton {
                text: "Decline"
                compact: true
                enabled: !root.store.waiting[root.store.selectedKey]
                onClicked: root.store.leave(root.store.selected)
            }
        }

        Composer {
            id: composer
            objectName: "composer"
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.small
            // A chat just opened may not be in the list yet.
            visible: root.state_ === "joined" || (!root.chat && root.running)
            enabled: root.running
            store: root.store
        }
    }
}
