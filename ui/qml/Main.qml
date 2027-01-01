import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "HurdlingCats"
import "HurdlingCats/logic.js" as Logic

Rectangle {
    id: root

    // Tests put their stand-in here.
    property var bridge: typeof logos !== "undefined" ? logos : null
    readonly property alias store: store
    readonly property bool narrow: !shell.twoPane
    property bool showSettings: false
    readonly property bool dialogOpen: newChatDialog.opened || groupDialog.opened || inviteLinkDialog.opened || confirmDialog.opened || renameDialog.opened || askDialog.opened || accountDialog.opened
                                       || infoDialog.opened || myCodeDialog.opened || verifyDialog.opened || pictureView.opened
    readonly property bool ready: store.loaded && store.adaptersLoaded
    readonly property bool usable: ready && store.adapters.length > 0
    // The hub has had long enough to answer.
    property bool late: false
    // Somebody's link, until a dialog shows it. It waits for what is open to close, and for the account it needs to be added.
    property var link: null
    property bool askedForAccount: false
    readonly property bool free: ready && !dialogOpen
    onFreeChanged: Qt.callLater(followLink)
    property int patience: 10000

    implicitWidth: 1100
    implicitHeight: 720
    color: Theme.palette.background

    function openSettings(section) {
        settings.show(section)
        showSettings = true
        settings.forceActiveFocus()
    }

    function takeLink(link_) {
        link = link_
        askedForAccount = false
        followLink()
    }

    function followLink() {
        if (!link || !free)
            return
        var theirs = store.adapters.filter(function (a) { return a.info.protocol === link.protocol && a.accounts.length > 0 })
        if (!theirs.length) {
            if (askedForAccount)
                return
            askedForAccount = true
            var protocol = Logic.named(link.protocol).slice(0, 40)
            var what = link.intent === "chat.group.join" ? "join " + (link.name || "a group") : "chat with " + (link.name || "somebody")
            return accountDialog.ask("Add a " + protocol + " account first",
                                     "You opened a link to " + what + " on " + protocol
                                     + ", and you have no account there yet. Once you have added one, this goes on.",
                                     "Add account", function () { store.addAccount() })
        }
        var now = link
        link = null
        var there = store.conversations.find(function (l) {
            return now.intent === "chat.contact.add" && l.conversation.kind === "direct" && l.conversation.peer === now.to && !Logic.isEnded(l)
                   && theirs.some(function (a) { return a.module === l.place.module })
        })
        if (there) {
            showSettings = false
            store.open(there.place)
        } else {
            newChatDialog.follow(now)
        }
    }

    function closeSettings() {
        showSettings = false
        shell.forceActiveFocus()
    }

    function goTo(tab) {
        closeSettings()
        store.setUi({ tab: tab })
        if (narrow)
            store.open(null)
        else if (store.selected)
            store.writing()
    }

    // A search or a tab is on the list's page, which a narrow window may not be showing.
    function showList() {
        closeSettings()
        if (narrow)
            store.open(null)
    }

    function askLeave(listed) {
        var ended = Logic.isEnded(listed)
        store.needsAdmin(listed, function (needed) {
            if (needed)
                askDialog.ask("Choose another admin first",
                              "You're the only admin of " + Logic.title(listed) + ". Once you leave, nobody could run it. "
                              + "Make somebody else an admin in the menu beside their name, then leave.",
                              "Show members", function () { root.showDetails(listed) })
            else
                askDialog.ask(ended ? "Delete this chat?" : "Leave " + Logic.title(listed) + "?",
                              ended ? "Its messages are removed from this computer." : Logic.leaveNote(listed),
                              ended ? "Delete" : "Leave", function () { store.leave(listed.place) })
        })
    }

    function showDetails(listed) {
        store.open(listed.place)
        if (store.panel !== "details")
            store.showPanel("details")
    }

    function setRole(place, member, role) {
        var who = Logic.person(member, place.module, store.names).name
        var change = function () {
            store.manage(place, { type: "set_role", address: member.address, role: role }, "Couldn't change what " + who + " may do")
        }
        if (role === "admin")
            askDialog.ask("Make " + who + " an admin?",
                          "They can then do here what you can, such as removing people. You may not be able to take it back.",
                          "Make admin", change)
        else
            change()
    }

    function askRemove(place, member) {
        var who = Logic.person(member, place.module, store.names).name
        var listed = store.index.byKey[Logic.key(place)]
        askDialog.ask("Remove " + who + " from " + (listed ? Logic.title(listed) : "this group") + "?",
                      "They get nothing new from it. What they already have stays with them.",
                      "Remove", function () { store.manage(place, { type: "remove", address: member.address }, "Couldn't remove " + who) })
    }

    function askDelete(message, place) {
        askDialog.ask("Delete this message?", "This can't be undone, and others may have seen it.", "Delete", function () {
            store.act(place, { type: "delete", key: message.key }, "Couldn't delete")
        })
    }

    function showInfo(message, place) {
        infoDialog.show(message, Logic.person(message.sender, place.module, store.names).name)
    }

    Store {
        id: store
        bridge: root.bridge
        onNoticed: function (text) { toast.show(text) }
        onLinkOpened: function (link) { root.takeLink(link) }
        onAdaptersChanged: Qt.callLater(root.followLink)
        onWriting: Qt.callLater(conversation.focusComposer)
        onCalled: root.closeSettings()
        onSelectedKeyChanged: shell.detailOpen = !!selected
        onPanelChanged: {
            side.panelOpen = panel !== ""
            if (panel === "thread")
                Qt.callLater(threadPanel.focusComposer)
        }
    }

    // Basecamp says nothing when its user switches apps, so keep looking.
    Timer {
        interval: 250
        repeat: true
        running: true
        onTriggered: {
            var w = root.Window.window
            // Basecamp still calls itself active after its window was closed into the tray.
            store.shown = !!w && w.visibility !== Window.Hidden && root.visible && Logic.onScreen(root.mapToGlobal(0, 0), w, root)
            if (store.shown && Qt.application.state === Qt.ApplicationActive)
                store.seen(Date.now())
            else
                store.unseen()
        }
    }

    Timer { running: !root.ready && !root.late; interval: root.patience; onTriggered: root.late = true }

    // Basecamp 0.4.2 activates a shortcut twice on every other press. Wrap what may not run twice.
    property bool pressed: false
    function once(action) {
        if (pressed)
            return
        pressed = true
        Qt.callLater(() => { root.pressed = false })
        action()
    }

    // Shortcuts of an app that is not in front still work, and are not wanted.
    readonly property bool keys: store.shown && !dialogOpen
    // Declared here because Basecamp takes over the shortcuts it finds when the app is shown.
    // Basecamp 0.4.2 loses every third Ctrl+K to its hidden Welcome page, so Ctrl+F is the one we show.
    Shortcut { sequences: ["Ctrl+F", "Ctrl+K"]; enabled: root.usable && root.keys; onActivated: { root.showList(); sidebar.focusSearch() } }
    Shortcut { sequence: "Ctrl+N"; enabled: root.usable && root.keys; onActivated: newChatDialog.begin("") }
    Shortcut { sequence: "Ctrl+1"; enabled: root.usable && root.keys; onActivated: root.goTo("chats") }
    Shortcut { sequence: "Ctrl+2"; enabled: root.usable && root.keys; onActivated: root.goTo("spaces") }
    Shortcut { sequence: "Alt+Down"; enabled: root.usable && root.keys && !root.showSettings; onActivated: root.once(() => sidebar.step(1, false)) }
    Shortcut { sequence: "Alt+Up"; enabled: root.usable && root.keys && !root.showSettings; onActivated: root.once(() => sidebar.step(-1, false)) }
    Shortcut { sequence: "Alt+Shift+Down"; enabled: root.usable && root.keys && !root.showSettings; onActivated: root.once(() => sidebar.step(1, true)) }
    Shortcut { sequence: "Alt+Shift+Up"; enabled: root.usable && root.keys && !root.showSettings; onActivated: root.once(() => sidebar.step(-1, true)) }
    Shortcut {
        sequence: "Ctrl+Shift+R"
        enabled: !!store.current && root.keys && !root.showSettings
        onActivated: root.once(() => store.isUnread(store.current) ? store.markRead(store.current) : store.markUnread(store.current))
    }
    Shortcut { sequence: "Ctrl+I"; enabled: !!store.selected && root.keys && !root.showSettings; onActivated: root.once(() => store.showPanel("details")) }
    Shortcut { sequence: "Ctrl+End"; enabled: !!store.selected && root.keys && !root.showSettings; onActivated: conversation.toNewest() }
    Shortcut { sequence: "Ctrl+,"; enabled: root.ready && root.keys; onActivated: root.openSettings(0) }
    Shortcut { sequence: "Ctrl+/"; enabled: root.ready && root.keys; onActivated: root.openSettings(2) }

    LogosStateView {
        objectName: "starting"
        anchors.fill: parent
        visible: !root.ready
        kind: root.late ? LogosStateView.Error : LogosStateView.Loading
        title: root.late ? "Hurdling Cats isn't answering." : "Starting…"
        rightActions: [
            LogosButton {
                objectName: "tryAgain"
                visible: root.late
                text: "Try again"
                onClicked: {
                    root.late = false
                    store.refreshAll()
                }
            }
        ]
    }

    LogosStateView {
        objectName: "firstRun"
        anchors.fill: parent
        visible: root.ready && !root.usable && !root.showSettings
        iconSource: Icons.chat
        title: "Your chats, in one list"
        message: "Add an account to begin. You sign in in the protocol's own settings app, then come back here."
        rightActions: [
            LogosButton {
                objectName: "firstAccount"
                variant: LogosButton.Variant.Primary
                text: "Add account"
                onClicked: store.addAccount()
            }
        ]
    }

    LogosListDetail {
        id: shell
        objectName: "shell"
        anchors.fill: parent
        visible: root.usable && !root.showSettings
        listWidth: width < 840 ? 260 : 320
        onDetailOpenChanged: {
            if (!detailOpen && !twoPane && store.selected)
                store.open(null)
            if (!detailOpen && !twoPane)
                Qt.callLater(sidebar.focusList)
        }

        // Esc, once nothing with the keyboard had a use for it.
        Keys.onPressed: function (event) {
            if (event.key === Qt.Key_Escape && twoPane) {
                conversation.toNewest()
                event.accepted = true
            }
        }

        list: Sidebar {
            id: sidebar
            store: store
            onNewChat: function (address) { newChatDialog.begin(address) }
            onSettingsRequested: function (section) { root.openSettings(section) }
            onMenuRequested: function (listed, item, at) { chatMenu.show(listed, item, at) }
            onCodeRequested: function (place) { myCodeDialog.show(place) }
        }

        detail: LogosSidePanel {
            id: side
            objectName: "side"
            title: store.panel === "thread" ? "Thread" : store.panel === "threads" ? "Threads" : "Details"
            onPanelOpenChanged: {
                if (panelOpen || store.panel === "")
                    return
                store.closePanel()
                // The panel takes the keyboard back as it closes.
                Qt.callLater(conversation.focusComposer)
            }

            content: Conversation {
                id: conversation
                store: store
                canGoBack: root.narrow
                onMenuRequested: function (listed, item, at) { chatMenu.show(listed, item, at) }
                onNameRequested: function (listed) { renameDialog.ask(store, listed) }
                onDeleteRequested: function (message, place) { root.askDelete(message, place) }
                onInfoRequested: function (message, place) { root.showInfo(message, place) }
                Keys.onEscapePressed: function (event) {
                    event.accepted = store.query !== "" && shell.twoPane
                    if (event.accepted)
                        sidebar.clearSearch()
                }
            }

            panel: Item {
                Loader {
                    anchors.fill: parent
                    active: store.panel === "details"
                    sourceComponent: DetailsPanel {
                        store: root.store
                        onNameRequested: function (listed) { renameDialog.ask(root.store, listed) }
                        onLeaveRequested: function (listed) { root.askLeave(listed) }
                        onInviteRequested: function (listed) {
                            if (listed.conversation.invites === "link")
                                inviteLinkDialog.begin(listed.place)
                            else
                                groupDialog.begin(listed.place, "")
                        }
                        onVerifyRequested: function (person) { verifyDialog.ask(root.store.titled.place, person) }
                        onMemberMenuRequested: function (member, item, at) { memberMenu.show(member, item, at) }
                    }
                }
                Loader {
                    anchors.fill: parent
                    active: store.panel === "threads"
                    sourceComponent: ThreadsPanel { store: root.store }
                }
                ThreadPanel {
                    id: threadPanel
                    anchors.fill: parent
                    visible: store.panel === "thread"
                    store: store
                    onDeleteRequested: function (message, place) { root.askDelete(message, place) }
                    onInfoRequested: function (message, place) { root.showInfo(message, place) }
                }
            }
        }
    }

    SettingsPage {
        id: settings
        anchors.fill: parent
        visible: root.showSettings && root.ready
        store: store
        onBack: root.closeSettings()
        onCodeRequested: function (place) { myCodeDialog.show(place) }
        Keys.onEscapePressed: root.closeSettings()
        onDisconnectRequested: function (adapter) {
            askDialog.ask("Disconnect " + Logic.clean(adapter.info.protocol) + "?",
                          "Its chats leave this list. Your account and its messages stay.",
                          "Disconnect", function () { store.disconnect(adapter.module) })
        }
    }

    LogosToast {
        id: toast
        objectName: "toast"
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 72
        width: Math.min(parent.width - 2 * Theme.spacing.large, 480)
        duration: 8000
    }

    ChatMenu {
        id: chatMenu
        objectName: "chatMenu"
        store: store
        onRename: function (listed) { renameDialog.ask(store, listed) }
        onDetails: function (listed) { root.showDetails(listed) }
        onLeave: function (listed) { root.askLeave(listed) }
        onCopy: function (text) { clipboard.copyText(text) }
    }

    LogosMenu {
        id: memberMenu
        objectName: "memberMenu"
        property var member: null
        property var place: null

        function show(of, item, at) {
            member = of
            place = store.selected
            if (at)
                popup(item, at.x, at.y)
            else
                popupUnder(item)
        }

        LogosMenuItem {
            text: "Message"
            onTriggered: store.message(memberMenu.place.module, memberMenu.place.account, memberMenu.member.address, null)
        }
        LogosMenuItem {
            objectName: "nameMember"
            text: "Name this person…"
            onTriggered: {
                var m = memberMenu.member
                var module = memberMenu.place.module
                renameDialog.askPerson(store, module, m, store.names[Logic.nameKey(module, m.address)])
            }
        }
        MenuEntry {
            objectName: "verifyMember"
            readonly property bool verified: !!memberMenu.member && store.isVerified(memberMenu.place.module, memberMenu.member.address)
            offered: !!memberMenu.member && (verified || store.canVerify(memberMenu.place.module))
            text: verified ? "Remove the Verified mark" : "Verify this person…"
            onTriggered: {
                if (verified)
                    store.verifyPerson(memberMenu.place.module, memberMenu.member.address, false)
                else
                    verifyDialog.ask(memberMenu.place, memberMenu.member)
            }
        }
        LogosMenuItem {
            text: "Copy address"
            onTriggered: clipboard.copyText(memberMenu.member.address)
        }
        MenuEntry {
            objectName: "roleItem"
            readonly property bool admin: !!memberMenu.member && memberMenu.member.role === "admin"
            offered: !!memberMenu.member && Logic.can(memberMenu.member, "set_role")
            text: admin ? "Remove as admin" : "Make admin…"
            onTriggered: root.setRole(memberMenu.place, memberMenu.member, admin ? "member" : "admin")
        }
        MenuEntry {
            objectName: "removeItem"
            offered: !!memberMenu.member && Logic.can(memberMenu.member, "remove")
            text: "Remove from group…"
            onTriggered: root.askRemove(memberMenu.place, memberMenu.member)
        }
    }

    TextEdit {
        id: clipboard
        visible: false
        textFormat: TextEdit.PlainText
        function copyText(what) {
            text = what
            selectAll()
            copy()
            text = ""
        }
    }

    NewChatDialog {
        id: newChatDialog
        parent: root
        store: store
        onGroupRequested: function (from) { groupDialog.begin(null, from) }
        onLinkPasted: function (link) { root.takeLink(link) }
        onCodeRequested: function (place) { myCodeDialog.show(place) }
    }

    GroupDialog {
        id: groupDialog
        parent: root
        store: store
        onLinkRequested: function (place) { inviteLinkDialog.begin(place) }
    }

    InviteLinkDialog {
        id: inviteLinkDialog
        parent: root
        store: store
    }

    ConfirmAdapterDialog {
        id: confirmDialog
        parent: root
        store: store
        onConnected: {
            root.showSettings = false
            store.setUi({ tab: "chats" })
        }
    }

    RenameDialog { id: renameDialog; parent: root }
    AskDialog { id: askDialog; objectName: "askDialog"; parent: root }
    AskDialog {
        id: accountDialog
        objectName: "accountDialog"
        parent: root
        // Without a yes, the link is done with.
        onClosed: if (done) root.link = null
    }
    InfoDialog { id: infoDialog; parent: root }
    PictureView { id: pictureView; parent: root; store: store }

    VerifyDialog {
        id: verifyDialog
        parent: root
        store: store
        onCodeRequested: function (place) { myCodeDialog.show(place) }
    }

    // After the dialogs that open it, to be above them.
    MyCodeDialog {
        id: myCodeDialog
        parent: root
        store: store
        onCopyRequested: function (text) { clipboard.copyText(text) }
    }
}
