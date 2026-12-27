import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

Rectangle {
    id: root

    required property var store
    readonly property int stopped: store.adapters.filter(function (a) { return a.state === "not_running" }).length

    signal newChat()
    signal adaptersRequested()
    signal menuRequested(var listed, var item)

    color: Theme.palette.backgroundInset

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: Theme.spacing.small
        spacing: Theme.spacing.small

        RowLayout {
            Layout.fillWidth: true
            LogosText {
                Layout.fillWidth: true
                text: "Hurdling Cats"
                font.pixelSize: 16
                font.weight: Theme.typography.weightBold
                elide: Text.ElideRight
            }
            LogosButton {
                objectName: "newChatButton"
                text: "New chat"
                compact: true
                enabled: root.store.adapters.some(function (a) { return a.accounts.length > 0 })
                onClicked: root.newChat()
            }
            LogosButton {
                objectName: "adaptersButton"
                text: "Adapters"
                compact: true
                onClicked: root.adaptersRequested()
            }
        }

        LogosSearchBar {
            objectName: "search"
            Layout.fillWidth: true
            placeholderText: "Search chats"
            onTextChanged: root.store.query = text
        }

        ListView {
            id: list
            objectName: "chatList"
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            spacing: 2
            boundsBehavior: Flickable.StopAtBounds
            model: root.store.chats
            LogosScrollBar.vertical: LogosScrollBar {}

            delegate: Rectangle {
                id: row

                required property string key
                required property string json
                readonly property var listed: JSON.parse(json)
                readonly property var chat: listed.conversation
                readonly property bool invited: chat.state.type === "invited"
                readonly property bool unread: chat.unread > 0 && !listed.mark.muted

                objectName: "chat:" + listed.place.module + ":" + listed.place.conversation
                width: ListView.view.width
                height: column.implicitHeight + Theme.spacing.medium
                radius: Theme.spacing.radiusLarge
                color: key === root.store.selectedKey ? Theme.palette.surface
                     : hover.hovered ? Theme.palette.surfaceRaised : "transparent"

                HoverHandler { id: hover }
                TapHandler {
                    onTapped: root.store.open(row.listed.place)
                }
                TapHandler {
                    acceptedButtons: Qt.RightButton
                    onTapped: root.menuRequested(row.listed, row)
                }

                ColumnLayout {
                    id: column
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.margins: Theme.spacing.small
                    spacing: 2

                    RowLayout {
                        Layout.fillWidth: true
                        LogosText {
                            Layout.fillWidth: true
                            text: Logic.title(row.listed)
                            elide: Text.ElideRight
                            font.weight: row.unread ? Theme.typography.weightBold : Theme.typography.weightMedium
                        }
                        LogosText {
                            text: Logic.time(row.chat.activity_ms, Date.now())
                            color: Theme.palette.textSecondary
                            font.pixelSize: 11
                        }
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        LogosText {
                            Layout.fillWidth: true
                            text: Logic.clean(row.chat.preview || (row.invited ? "You are invited" : row.chat.unread ? "New messages" : ""))
                            elide: Text.ElideRight
                            color: row.unread ? Theme.palette.text : Theme.palette.textSecondary
                            font.pixelSize: Theme.typography.secondaryText
                        }
                        Rectangle {
                            visible: row.chat.unread > 0
                            implicitWidth: Math.max(18, count.implicitWidth + 10)
                            implicitHeight: 18
                            radius: 9
                            color: row.listed.mark.muted ? Theme.palette.surfaceContrast : Theme.palette.accentOrangeDeep
                            LogosText {
                                id: count
                                anchors.centerIn: parent
                                text: row.chat.unread > 999 ? "999+" : row.chat.unread
                                font.pixelSize: 11
                                font.weight: Theme.typography.weightBold
                            }
                        }
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spacing.tiny
                        Chip { text: Logic.clean(row.listed.protocol) }
                        Chip { visible: row.listed.mark.pinned; text: "Pinned" }
                        Chip { visible: row.listed.mark.muted; text: "Muted" }
                        Chip { visible: row.invited; text: "Invitation"; tone: Theme.palette.accentOrange }
                        Chip { visible: row.chat.state.type === "read_only"; text: "Read only" }
                        Item { Layout.fillWidth: true }
                    }
                    RowLayout {
                        visible: row.invited
                        Layout.topMargin: 2
                        LogosButton {
                            objectName: "accept"
                            text: root.store.waiting[row.key] === "accept_invite" ? "Accepting..." : "Accept"
                            compact: true
                            variant: LogosButton.Variant.Primary
                            enabled: !root.store.waiting[row.key]
                            onClicked: root.store.accept(row.listed.place)
                        }
                        LogosButton {
                            objectName: "decline"
                            text: root.store.waiting[row.key] === "leave" ? "Declining..." : "Decline"
                            compact: true
                            enabled: !root.store.waiting[row.key]
                            onClicked: root.store.leave(row.listed.place)
                        }
                    }
                }
            }

            ColumnLayout {
                visible: list.count === 0
                anchors.centerIn: parent
                width: parent.width - Theme.spacing.large * 2
                spacing: Theme.spacing.medium
                LogosText {
                    objectName: "emptyText"
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                    color: Theme.palette.textSecondary
                    text: !root.store.loaded ? "Waiting for Hurdling Cats..."
                        : root.store.adapters.length === 0
                          ? "No chat protocol is connected yet. Add an account with a protocol's settings app."
                        : root.store.conversations.length ? "No chat matches your search."
                        : root.stopped === root.store.adapters.length ? "Your adapters are not running."
                        : "No chats yet."
                }
                LogosButton {
                    objectName: "firstAccount"
                    Layout.alignment: Qt.AlignHCenter
                    visible: root.store.loaded && root.store.adapters.length === 0
                    variant: LogosButton.Variant.Primary
                    text: "Add account"
                    onClicked: root.store.addAccount()
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            visible: root.stopped > 0
            LogosText {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                color: Theme.palette.warning
                font.pixelSize: Theme.typography.secondaryText
                text: root.stopped === 1 ? "1 adapter is not running" : root.stopped + " adapters are not running"
            }
            LogosButton {
                objectName: "reconnectButton"
                text: root.store.reconnect ? "Reconnecting..." : "Reconnect"
                compact: true
                enabled: !root.store.reconnect
                onClicked: root.store.startReconnect()
            }
        }
    }
}
