import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Icons
import Logos.Layouts

import "logic.js" as Logic

ColumnLayout {
    id: root

    required property var store

    signal back()
    signal disconnectRequested(var adapter)
    signal codeRequested(var place)

    function show(section) {
        sections.currentIndex = section
    }

    function accountState(state) {
        switch (state.type) {
        case "online": return "Online"
        case "connecting": return "Connecting…"
        case "offline": return "Offline: " + Logic.clean(state.value)
        case "attention": return "Needs attention: " + Logic.clean(state.value)
        }
        return "Unknown state"
    }

    readonly property var keys: [
        ["Ctrl+F, Ctrl+K", "Search"], ["Ctrl+N", "New chat"], ["Ctrl+1, Ctrl+2", "Chats, Spaces"],
        ["Alt+Down, Alt+Up", "Next, previous in the list"], ["Alt+Shift+Down, Alt+Shift+Up", "The same, unread only"],
        ["Ctrl+Shift+R", "Mark as unread or read"], ["Ctrl+I", "Details"], ["Ctrl+End", "Newest message"],
        ["Ctrl+,", "Settings"], ["Ctrl+/", "This list"],
        store.ui.sendWith === "ctrl" ? ["Ctrl+Enter, Enter", "Send, new line"] : ["Enter, Shift+Enter", "Send, new line"],
        ["Up, in an empty message", "Edit your last message"],
        ["Shift+Tab, in the message", "To the messages above"],
        ["On a message", "Up and Down move, R reply, T thread, E edit, Del delete, C copy, Menu for more, Esc back"],
        ["In the list", "Up and Down move, Enter opens, Menu for more, Left and Right close and open spaces"],
        ["Esc", "Close, clear or go back"]
    ]

    // Before the words for a state, which say the same.
    component Lamp: Rectangle {
        property bool on: false
        implicitWidth: 8
        implicitHeight: 8
        radius: 4
        color: on ? Theme.palette.success : Theme.palette.warning
    }

    spacing: 0

    LogosPageBar {
        Layout.fillWidth: true
        visible: !sections.showingSection
        title: "Settings"
        canGoBack: true
        backButtonItem.objectName: "settingsBack"
        onBackRequested: root.back()
    }

    LogosSections {
        id: sections
        objectName: "sections"
        Layout.fillWidth: true
        Layout.fillHeight: true
        title: showingSection ? "Settings" : ""
        sections: [{ title: "Accounts" }, { title: "Chats" }, { title: "Keyboard" }]

        StackLayout {
            anchors.fill: parent
            currentIndex: sections.currentIndex

            Item {
                LogosScrollView {
                    id: accountsPage
                    anchors.fill: parent
                    contentWidth: availableWidth
                    ColumnLayout {
                        width: accountsPage.availableWidth
                        spacing: Theme.spacing.medium

                        Flow {
                            Layout.fillWidth: true
                            Layout.margins: Theme.spacing.large
                            Layout.bottomMargin: 0
                            spacing: Theme.spacing.small
                            LogosButton {
                                objectName: "addAccount"
                                text: "Add account"
                                variant: LogosButton.Variant.Primary
                                compact: true
                                onClicked: root.store.addAccount()
                            }
                            LogosButton {
                                objectName: "reconnectAll"
                                visible: root.store.adapters.some(function (a) { return a.state === "not_running" })
                                enabled: !root.store.reconnect
                                text: root.store.reconnect ? "Reconnecting…" : "Reconnect"
                                compact: true
                                onClicked: root.store.startReconnect()
                            }
                        }

                        Repeater {
                            model: root.store.adapters
                            Rectangle {
                                id: card
                                required property var modelData
                                readonly property bool running: modelData.state === "running"
                                objectName: "adapter:" + modelData.module
                                Layout.fillWidth: true
                                Layout.leftMargin: Theme.spacing.large
                                Layout.rightMargin: Theme.spacing.large
                                implicitHeight: lines.implicitHeight + Theme.spacing.medium * 2
                                radius: Theme.spacing.radiusLarge
                                color: Theme.palette.background

                                ColumnLayout {
                                    id: lines
                                    anchors.left: parent.left
                                    anchors.right: parent.right
                                    anchors.top: parent.top
                                    anchors.margins: Theme.spacing.medium
                                    spacing: Theme.spacing.small

                                    RowLayout {
                                        Layout.fillWidth: true
                                        LogosText {
                                            Layout.fillWidth: true
                                            elide: Text.ElideRight
                                            text: Logic.clean(card.modelData.info.protocol)
                                            font.weight: Theme.typography.weightBold
                                        }
                                        Lamp { on: card.running }
                                        LogosText {
                                            text: card.running ? "Running" : card.modelData.state === "not_running" ? "Isn't running" : "Needs an update"
                                            color: card.running ? Theme.palette.success : Theme.palette.warning
                                            font.pixelSize: Theme.typography.secondaryText
                                        }
                                        LogosIconButton {
                                            id: cardMore
                                            objectName: "adapterMore"
                                            flat: true
                                            size: 28
                                            iconSize: 16
                                            iconSource: LogosIcons.more
                                            Accessible.name: "More about " + Logic.clean(card.modelData.info.protocol)
                                            onClicked: {
                                                cardMenu.adapter = card.modelData
                                                cardMenu.popupUnder(cardMore)
                                            }
                                        }
                                    }
                                    LogosText {
                                        visible: root.store.notReconnected.indexOf(card.modelData.module) >= 0
                                        Layout.fillWidth: true
                                        wrapMode: Text.Wrap
                                        color: Theme.palette.warning
                                        font.pixelSize: Theme.typography.secondaryText
                                        text: visible ? root.store.whyNot(card.modelData.module) : ""
                                    }
                                    Repeater {
                                        model: card.modelData.accounts
                                        ColumnLayout {
                                            id: account
                                            required property var modelData
                                            Layout.fillWidth: true
                                            spacing: 0
                                            LogosText {
                                                visible: text !== ""
                                                Layout.fillWidth: true
                                                elide: Text.ElideRight
                                                text: Logic.clean(account.modelData.name)
                                            }
                                            LogosText {
                                                objectName: "accountThrowaway"
                                                visible: !!account.modelData.temporary
                                                Layout.fillWidth: true
                                                wrapMode: Text.Wrap
                                                color: Theme.palette.textSecondary
                                                text: "Throwaway: it and its chats are erased when you close Basecamp."
                                            }
                                            LogosCopyableText {
                                                objectName: "accountAddress"
                                                visible: text !== ""
                                                Layout.fillWidth: true
                                                text: Logic.clean(account.modelData.address)
                                                copyText: account.modelData.address
                                                textColor: Theme.palette.textSecondary
                                                textItem.wrapMode: TextEdit.WrapAnywhere
                                            }
                                            LogosLink {
                                                objectName: "accountCode"
                                                visible: !!account.modelData.address
                                                Layout.bottomMargin: Theme.spacing.tiny
                                                text: "QR code or link"
                                                labelItem.font.pixelSize: Theme.typography.secondaryText
                                                onActivated: root.codeRequested({ module: card.modelData.module, account: account.modelData.id })
                                            }
                                            RowLayout {
                                                readonly property bool online: account.modelData.state.type === "online"
                                                spacing: 6
                                                Lamp { on: parent.online; Layout.alignment: Qt.AlignTop; Layout.topMargin: 4 }
                                                LogosText {
                                                    objectName: "accountState"
                                                    Layout.fillWidth: true
                                                    wrapMode: Text.Wrap
                                                    font.pixelSize: Theme.typography.secondaryText
                                                    color: parent.online ? Theme.palette.textSecondary : Theme.palette.warning
                                                    text: root.accountState(account.modelData.state)
                                                }
                                            }
                                        }
                                    }
                                    LogosButton {
                                        objectName: "openSettings"
                                        text: "Open settings"
                                        compact: true
                                        onClicked: root.store.launch(card.modelData.info.settings_app)
                                    }
                                    LogosText {
                                        Layout.fillWidth: true
                                        elide: Text.ElideRight
                                        color: Theme.palette.textTertiary
                                        font.pixelSize: 11
                                        text: "Module: " + Logic.clean(card.modelData.module)
                                    }
                                }
                            }
                        }
                        Item { Layout.preferredHeight: Theme.spacing.small }
                    }
                }
            }

            Item {
                ColumnLayout {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    spacing: 0
                    LogosListRow {
                        objectName: "sendWithRow"
                        Layout.fillWidth: true
                        title: "Send with"
                        subtitle: root.store.ui.sendWith === "ctrl" ? "Enter starts a new line" : "Shift+Enter starts a new line"
                        subtitleWraps: true
                        accessory: LogosComboBox {
                            implicitWidth: 130
                            model: ["Enter", "Ctrl+Enter"]
                            currentIndex: root.store.ui.sendWith === "ctrl" ? 1 : 0
                            onActivated: function (index) { root.store.setUi({ sendWith: index ? "ctrl" : "enter" }) }
                        }
                    }
                    LogosListRow {
                        objectName: "markReadRow"
                        Layout.fillWidth: true
                        title: "Mark chats read when I see them"
                        subtitle: "Off: only sending, and Mark as read, do it"
                        subtitleWraps: true
                        accessory: LogosSwitch {
                            checked: root.store.ui.markRead
                            onToggled: root.store.setUi({ markRead: checked })
                        }
                    }
                    LogosListRow {
                        objectName: "previewsRow"
                        Layout.fillWidth: true
                        title: "Show message previews in the list"
                        accessory: LogosSwitch {
                            checked: root.store.ui.previews
                            onToggled: root.store.setUi({ previews: checked })
                        }
                    }
                    LogosListRow {
                        id: alertsRow
                        objectName: "alertsRow"
                        readonly property int level: Logic.ALERTS.findIndex(function (a) { return a.is === root.store.ui.alerts })
                        Layout.fillWidth: true
                        title: "Notifications"
                        subtitle: root.store.ui.alerts === "off" ? "You aren't told of new messages while you do something else"
                                : root.store.alerts.why !== "" ? "None arrive: " + root.store.alerts.why
                                : Logic.ALERTS[Math.max(0, level)].note
                        subtitleWraps: true
                        accessory: LogosComboBox {
                            objectName: "alerts"
                            implicitWidth: 180
                            model: Logic.ALERTS.map(function (a) { return a.label })
                            currentIndex: alertsRow.level
                            onActivated: function (index) { root.store.setUi({ alerts: Logic.ALERTS[index].is }) }
                        }
                    }
                    LogosListRow {
                        objectName: "keptRow"
                        Layout.fillWidth: true
                        title: "Drafts and unsent messages"
                        subtitle: root.store.keptIn === "opening" ? "Not kept yet: the system keyring hasn't answered"
                                : root.store.keptWhy !== "" ? "Lost when you quit: " + root.store.keptWhy
                                : root.store.keptIn === "keyring" ? "Kept on this computer when you quit, encrypted"
                                : "Kept on this computer when you quit, without real encryption: no system keyring can be reached for the key"
                        subtitleWraps: true
                        showSeparator: false
                    }
                }
            }

            Item {
                LogosScrollView {
                    id: keysPage
                    anchors.fill: parent
                    contentWidth: availableWidth
                    ColumnLayout {
                        width: keysPage.availableWidth
                        spacing: Theme.spacing.medium
                        Item { Layout.preferredHeight: Theme.spacing.tiny }
                        Repeater {
                            model: root.keys
                            GridLayout {
                                required property var modelData
                                Layout.fillWidth: true
                                Layout.leftMargin: Theme.spacing.large
                                Layout.rightMargin: Theme.spacing.large
                                columns: keysPage.width < 480 ? 1 : 2
                                rowSpacing: 2
                                LogosText {
                                    Layout.preferredWidth: 220
                                    Layout.alignment: Qt.AlignTop
                                    text: parent.modelData[0]
                                    color: Theme.palette.textSecondary
                                }
                                LogosText {
                                    Layout.fillWidth: true
                                    text: parent.modelData[1]
                                    wrapMode: Text.Wrap
                                }
                            }
                        }
                        Item { Layout.preferredHeight: Theme.spacing.small }
                    }
                }
            }
        }
    }

    LogosMenu {
        id: cardMenu
        property var adapter: null
        LogosMenuItem {
            objectName: "disconnect"
            text: "Disconnect…"
            onTriggered: root.disconnectRequested(cardMenu.adapter)
        }
    }
}
