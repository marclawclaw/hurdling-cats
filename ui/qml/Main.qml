import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "HurdlingCats"
import "HurdlingCats/logic.js" as Logic

Rectangle {
    id: root

    // Tests put their stand-in here.
    property var bridge: typeof logos !== "undefined" ? logos : null
    readonly property alias store: store
    readonly property bool narrow: width < 720
    property bool showAdapters: false

    readonly property var attention: store.adapters.reduce(function (all, a) {
        return all.concat(a.accounts.filter(function (x) { return x.state.type === "attention" }).map(function (x) {
            return { app: a.info.settings_app, who: a.info.protocol + " · " + x.address, what: x.state.value }
        }))
    }, [])

    implicitWidth: 1100
    implicitHeight: 720
    color: Theme.palette.background

    Store {
        id: store
        bridge: root.bridge
        chatShown: !root.showAdapters && !(root.narrow && membersWanted)
    }

    // Basecamp says nothing when its user switches apps, so keep looking.
    Timer {
        interval: 250
        repeat: true
        running: true
        onTriggered: {
            var w = root.Window.window
            store.shown = !!w && root.visible && Logic.onScreen(root.mapToGlobal(0, 0), w, root)
            if (store.shown && Qt.application.state === Qt.ApplicationActive)
                store.seen(Date.now())
        }
    }

    ChatMenu {
        id: chatMenu
        store: store
        onRename: function (listed) { renameDialog.ask(listed) }
        onLeave: function (listed) {
            askDialog.ask("Leave this chat?", Logic.title(listed), "Leave", function () { store.leave(listed.place) })
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        Repeater {
            model: root.attention
            LogosNotice {
                required property var modelData
                Layout.fillWidth: true
                Layout.margins: Theme.spacing.small
                severity: LogosNotice.Warning
                title: Logic.clean(modelData.who)
                message: Logic.clean(modelData.what)
                actions: [
                    LogosButton {
                        text: "Open settings"
                        compact: true
                        onClicked: store.launch(modelData.app)
                    }
                ]
            }
        }

        LogosNotice {
            objectName: "notice"
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.small
            visible: store.notice !== ""
            title: store.notice
            closable: true
            onDismissed: {
                store.notice = ""
                shown = true
            }
        }

        LogosNotice {
            objectName: "notReconnected"
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.small
            visible: store.notReconnected.length > 0
            severity: LogosNotice.Warning
            title: "Some adapters did not start"
            message: store.notReconnected.map(function (m) {
                var a = store.adapter(m)
                return a ? Logic.clean(a.info.protocol) + ": close the app \"" + Logic.clean(a.info.settings_app)
                           + "\" in Basecamp, then reconnect." : Logic.clean(m)
            }).join("\n")
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0

            Sidebar {
                id: sidebar
                visible: !root.showAdapters && (!root.narrow || !store.selected)
                Layout.fillWidth: root.narrow
                Layout.preferredWidth: root.narrow ? -1 : 340
                Layout.fillHeight: true
                store: store
                onNewChat: newChatDialog.open()
                onAdaptersRequested: root.showAdapters = true
                onMenuRequested: function (listed, item) { chatMenu.show(listed, item) }
            }

            Rectangle {
                visible: sidebar.visible && thread.visible
                Layout.preferredWidth: 1
                Layout.fillHeight: true
                color: Theme.palette.borderSubtle
            }

            Thread {
                id: thread
                visible: !root.showAdapters && (!root.narrow || !!store.selected)
                         && !(root.narrow && store.membersWanted)
                Layout.fillWidth: true
                Layout.fillHeight: true
                store: store
                narrow: root.narrow
                onMenuRequested: function (listed, item) { chatMenu.show(listed, item) }
                onDeleteRequested: function (key) {
                    askDialog.ask("Delete this message?", "This cannot be undone.", "Delete", function () {
                        store.act({ type: "delete", key: key }, "Could not delete")
                    })
                }
            }

            MembersPane {
                visible: !root.showAdapters && !!store.selected && store.membersWanted
                Layout.fillWidth: root.narrow
                Layout.preferredWidth: root.narrow ? -1 : 260
                Layout.fillHeight: true
                store: store
            }

            AdaptersPage {
                visible: root.showAdapters
                Layout.fillWidth: true
                Layout.fillHeight: true
                store: store
                onBack: root.showAdapters = false
                onDisconnectRequested: function (adapter) {
                    askDialog.ask("Disconnect " + Logic.clean(adapter.info.protocol) + "?",
                                  "Its chats leave the list here. The account itself is not touched.",
                                  "Disconnect", function () { store.disconnect(adapter.module) })
                }
            }
        }
    }

    NewChatDialog {
        id: newChatDialog
        parent: root
        store: store
    }

    ConfirmAdapterDialog {
        parent: root
        store: store
        onConnected: root.showAdapters = false
    }

    RenameDialog {
        id: renameDialog
        parent: root
        store: store
    }

    AskDialog {
        id: askDialog
        parent: root
    }
}
