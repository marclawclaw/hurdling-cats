import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Icons

import "logic.js" as Logic

Item {
    id: root

    required property var store
    readonly property bool spaces: store.ui.tab === "spaces"
    readonly property bool searching: store.query.trim() !== ""
    readonly property bool filtered: store.filter.unread || store.filter.account !== ""
    readonly property var accounts: store.adapters.reduce(function (all, a) {
        return all.concat(a.accounts.map(function (x) {
            return { key: JSON.stringify([a.module, x.id]), label: Logic.accountLabel(a.accounts, x, a.info.protocol),
                     place: { module: a.module, account: x.id }, address: Logic.clean(x.address), protocol: Logic.clean(a.info.protocol),
                     connecting: x.state.type === "connecting", attention: x.state.type === "attention" }
        }))
    }, [])
    readonly property var troubles: Logic.troubles(store.adapters)

    signal newChat(string address)
    signal settingsRequested(int section)
    signal codeRequested(var place)
    signal menuRequested(var listed, var item, var at)

    function focusSearch() {
        search.textInput.forceActiveFocus()
        search.textInput.selectAll()
    }

    function focusList() {
        if (!search.textInput.activeFocus)
            list.forceActiveFocus()
    }

    function clearSearch() {
        search.text = ""
    }

    function rowAt(i) {
        return i >= 0 && i < store.rows.count ? JSON.parse(store.rows.get(i).json) : null
    }

    function activate(row) {
        if (!row)
            return
        switch (row.type) {
        case "chat":
        case "channel":
            return store.open(store.index.byKey[row.chat].place)
        case "space": return store.toggleUi("open", row.id)
        case "section": return store.toggleUi("closed", row.id)
        case "more": return store.toggleExpanded(row.id)
        case "earlier": return store.toggleExpanded("earlier")
        case "message": return store.goTo(store.index.byKey[row.of].place, row.message)
        case "moreFound": return store.search.toggle(row.id)
        case "start": return newChat(row.address)
        case "found":
            clearSearch()
            if (!store.ui.open[row.id])
                store.toggleUi("open", row.id)
            store.setUi({ tab: "spaces" })
            return show("space:" + row.id)
        }
    }

    // Rows that only say something.
    function idle(row) {
        return row.type === "heading" || row.type === "note"
    }

    // What the row menu is about: a chat, a channel or a space.
    function listedOf(row) {
        return !row ? null : row.chat ? store.index.byKey[row.chat]
             : row.type === "space" ? store.spaces.find(function (s) { return Logic.spaceKey(s) === row.id }) : null
    }

    function show(key) {
        for (var i = 0; i < store.rows.count; ++i)
            if (store.rows.get(i).key === key) {
                list.currentIndex = i
                return list.positionViewAtIndex(i, ListView.Contain)
            }
    }

    // The next or previous chat of the list, from the open one.
    function step(by, unreadOnly) {
        var rows = []
        for (var i = 0; i < store.rows.count; ++i)
            rows.push(rowAt(i))
        var at = rows.findIndex(function (r) { return r.chat === store.selectedKey })
        for (i = at < 0 && by < 0 ? rows.length - 1 : at + by; i >= 0 && i < rows.length; i += by) {
            var r = rows[i]
            if (r.chat && r.chat !== store.selectedKey && (!unreadOnly || r.bold || r.badge.tone !== "")) {
                activate(r)
                return show(r.key)
            }
        }
    }

    function _move(by) {
        var i = list.currentIndex + by
        while (i >= 0 && i < list.count && idle(rowAt(i)))
            i += by
        if (i < 0 || i >= list.count)
            return
        list.currentIndex = i
        list.positionViewAtIndex(i, ListView.Contain)
    }

    function _enterList() {
        list.currentIndex = -1
        _move(1)
        list.forceActiveFocus()
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.rightMargin: Theme.spacing.tiny
            spacing: 0
            LogosTabBar {
                id: tabs
                Layout.fillWidth: true
                edgeColor: Theme.palette.backgroundSecondary
                trackColor: "transparent"
                currentIndex: root.spaces ? 1 : 0
                LogosTabButton {
                    objectName: "chatsTab"
                    text: "Chats" + (root.store.tabCounts.chats ? " " + Logic.count(root.store.tabCounts.chats) : "")
                    onClicked: root.store.setUi({ tab: "chats" })
                }
                LogosTabButton {
                    objectName: "spacesTab"
                    text: "Spaces" + (root.store.tabCounts.spaces ? " " + Logic.count(root.store.tabCounts.spaces) : "")
                    onClicked: root.store.setUi({ tab: "spaces" })
                }
            }
            LogosIconButton {
                objectName: "newChatButton"
                flat: true
                size: Theme.size.controlSmall
                iconSource: Icons.plus
                iconColor: Theme.palette.text
                Accessible.name: "New chat"
                enabled: root.accounts.length > 0
                onClicked: root.newChat("")
                LogosToolTip { text: "New chat"; placement: 7; visible: parent.hovered }
            }
            LogosIconButton {
                id: more
                objectName: "listMenuButton"
                flat: true
                size: Theme.size.controlSmall
                iconSource: LogosIcons.more
                iconColor: Theme.palette.text
                Accessible.name: "More"
                onClicked: listMenu.popupUnder(more)
            }
        }

        LogosSearchBar {
            id: search
            objectName: "search"
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.small
            Layout.preferredHeight: Theme.touch ? Theme.size.touchTarget : 36
            topPadding: 0
            bottomPadding: 0
            placeholderText: "Search"
            shortcutHint: text === "" ? "Ctrl+F" : ""
            onTextChanged: root.store.query = text
            onSubmitted: {
                for (var i = 0; i < root.store.rows.count; ++i)
                    if (!root.idle(root.rowAt(i)))
                        return root.activate(root.rowAt(i))
            }
            Keys.onDownPressed: root._enterList()
            Keys.onEscapePressed: function (event) {
                event.accepted = text !== ""
                text = ""
            }
        }

        RowLayout {
            objectName: "filterLine"
            visible: root.filtered && !root.searching
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spacing.medium
            Layout.rightMargin: Theme.spacing.medium
            Layout.bottomMargin: Theme.spacing.small
            LogosText {
                Layout.fillWidth: true
                elide: Text.ElideRight
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                text: {
                    var a = root.accounts.find(function (x) { return x.key === root.store.filter.account })
                    return [root.store.filter.unread ? "Unread only" : "", a ? "Only " + a.label : ""].filter(Boolean).join(" · ")
                }
            }
            LogosLink {
                text: "Clear"
                onActivated: root.store.filter = { unread: false, account: "" }
            }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 1
            color: Theme.palette.borderSubtle
        }

        ListView {
            id: list
            objectName: "chatList"
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            topMargin: Theme.spacing.tiny
            bottomMargin: Theme.spacing.tiny
            model: root.store.rows
            currentIndex: -1
            highlightFollowsCurrentItem: false
            keyNavigationEnabled: false
            activeFocusOnTab: true
            reuseItems: false
            LogosScrollBar.vertical: LogosScrollBar {}

            // Where each tab was scrolled to.
            property var places: ({})
            property string showing: ""
            Connections {
                target: root.store
                function onUiChanged() {
                    if (root.store.ui.tab === list.showing)
                        return
                    list.places[list.showing] = list.contentY
                    list.showing = root.store.ui.tab
                    list.currentIndex = -1
                    Qt.callLater(function () {
                        list.contentY = list.places[list.showing] || 0
                        list.returnToBounds()
                    })
                }
            }

            onActiveFocusChanged: if (activeFocus && currentIndex < 0) {
                root.show("chat:" + root.store.selectedKey)
                if (currentIndex < 0)
                    root._move(1)
            }
            Keys.onUpPressed: currentIndex > 0 ? root._move(-1) : search.textInput.forceActiveFocus()
            Keys.onDownPressed: root._move(1)
            Keys.onPressed: function (event) {
                var row = root.rowAt(currentIndex)
                if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                    root.activate(row)
                } else if (event.key === Qt.Key_Menu && root.listedOf(row)) {
                    root.menuRequested(root.listedOf(row), currentItem, null)
                } else if ((event.key === Qt.Key_Left || event.key === Qt.Key_Right) && row && row.open !== undefined) {
                    if (row.open !== (event.key === Qt.Key_Right))
                        root.activate(row)
                } else if (event.key === Qt.Key_Escape && root.searching) {
                    root.clearSearch()
                } else {
                    return
                }
                event.accepted = true
            }

            delegate: Rectangle {
                id: line

                required property int index
                required property string key
                required property string json
                readonly property var row: JSON.parse(json)
                readonly property bool idle: root.idle(row)
                // Nothing to tell apart while there is only one.
                readonly property var protocol: root.store.adapters.length > 1 && root.store.protocols[row.module] || null
                readonly property bool open: !!row.chat && row.chat === root.store.selectedKey

                objectName: key
                width: ListView.view.width
                height: content.height
                color: open ? Theme.palette.surface
                     : hover.hovered && !idle ? Theme.palette.overlayLight : "transparent"
                border.width: list.activeFocus && list.currentIndex === index ? Theme.size.focusWidth : 0
                border.color: Theme.palette.focus

                Accessible.role: Accessible.ListItem
                Accessible.name: row.type === "message" ? row.title + ", " + row.time + ", " + row.line
                               : row.title + (row.verified ? ", verified" : "") + (protocol ? ", " + protocol.name : "")

                Rectangle {
                    objectName: "openBar"
                    visible: line.open
                    width: 3
                    height: parent.height
                    color: Theme.palette.accentOrange
                }
                Loader {
                    id: content
                    width: parent.width
                    sourceComponent: line.row.type === "chat" || line.row.type === "message" ? chat : line.row.type === "note" ? note : tree
                }
                Component { id: chat; ChatRow { row: line.row; protocol: line.protocol } }
                Component { id: tree; TreeRow { row: line.row; protocol: line.protocol } }
                Component {
                    id: note
                    LogosText {
                        objectName: "searchNote"
                        leftPadding: Theme.spacing.medium
                        rightPadding: Theme.spacing.medium
                        topPadding: Theme.spacing.tiny
                        bottomPadding: Theme.spacing.small
                        text: line.row.title
                        wrapMode: Text.Wrap
                        color: Theme.palette.textTertiary
                        font.pixelSize: 11
                    }
                }

                HoverHandler { id: hover; cursorShape: line.idle ? Qt.ArrowCursor : Qt.PointingHandCursor }
                TapHandler {
                    id: tap
                    onTapped: {
                        list.currentIndex = line.index
                        root.activate(line.row)
                    }
                    onLongPressed: line.menu(point.position)
                }
                TapHandler {
                    acceptedButtons: Qt.RightButton
                    onTapped: function (point) { line.menu(point.position) }
                }

                function menu(at) {
                    var listed = root.listedOf(row)
                    if (listed)
                        root.menuRequested(listed, line, at)
                }
            }

            // Nothing to list, and why.
            LogosStateView {
                objectName: "emptyList"
                readonly property bool addresses: root.accounts.length > 0 && !root.searching && !root.filtered && !root.spaces
                // An account's chats may be there, and not be given: "No chats yet" would look as if they were lost.
                readonly property bool kept: addresses && root.accounts.some(function (a) { return a.attention })
                anchors.fill: parent
                anchors.bottomMargin: parent.height * 0.3
                visible: list.count === 0 && root.store.loaded
                iconSource: root.searching ? Icons.search : root.store.filter.unread ? Icons.check : root.spaces ? Icons.group : Icons.chat
                kind: addresses && root.accounts.some(function (a) { return a.connecting }) ? LogosStateView.Loading
                                                                                            : LogosStateView.Empty
                title: root.searching ? "No match for " + Logic.clean(root.store.query.trim())
                     : root.store.filter.unread ? "Nothing unread"
                     : root.spaces ? "No spaces"
                     : kind === LogosStateView.Loading ? "Loading chats…" : kept ? "Your chats can't be shown now" : "No chats yet"
                message: root.searching ? Logic.searchNote(root.store.search, false) : root.filtered ? "" : root.spaces ? "Spaces you join show up here."
                       : kind !== LogosStateView.Empty || !addresses ? ""
                       : kept ? "An account needs attention, see below."
                       : own.count > 0 ? "Give others your address, or write to theirs." : "Start one, or join one with an invitation."
                rightActions: [
                    LogosButton {
                        visible: list.count === 0 && root.accounts.length > 0 && !root.searching && !root.filtered && !root.spaces
                        text: "New chat"
                        compact: true
                        variant: LogosButton.Variant.Primary
                        onClicked: root.newChat("")
                    }
                ]
            }

            Column {
                visible: list.count === 0 && root.store.loaded && !root.searching && !root.filtered && !root.spaces
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: Theme.spacing.medium
                spacing: Theme.spacing.small
                Repeater {
                    id: own
                    model: root.accounts.filter(function (a) { return a.address !== "" })
                    Column {
                        id: account
                        required property var modelData
                        width: parent.width
                        LogosText {
                            objectName: "emptyWhose"
                            // Several identities of one protocol are told apart.
                            readonly property bool several: own.model.filter(function (a) { return a.protocol === account.modelData.protocol }).length > 1
                            width: parent.width
                            elide: Text.ElideRight
                            text: several ? account.modelData.label : "Your " + account.modelData.protocol + " address"
                            color: Theme.palette.textTertiary
                            font.pixelSize: 11
                        }
                        LogosCopyableText {
                            objectName: "emptyAddress"
                            width: parent.width
                            text: Logic.short(account.modelData.address)
                            copyText: account.modelData.address
                        }
                        LogosLink {
                            objectName: "emptyCode"
                            text: "QR code or link"
                            labelItem.font.pixelSize: Theme.typography.secondaryText
                            onActivated: root.codeRequested(account.modelData.place)
                        }
                    }
                }
            }
        }

        // What is not working, with its fix one tap away.
        Repeater {
            model: root.troubles.length > 2
                   ? [{ text: root.troubles.length + " accounts need attention", fix: "", module: "" }] : root.troubles
            LogosAbstractButton {
                id: trouble
                required property var modelData
                objectName: "trouble"
                Layout.fillWidth: true
                implicitHeight: Theme.touch ? Theme.size.touchTarget : 32
                enabled: !(modelData.fix === "reconnect" && root.store.reconnect)
                Accessible.name: modelData.text
                onClicked: modelData.fix === "reconnect" ? root.store.startReconnect()
                         : modelData.fix === "settings" ? root.store.launch(root.store.adapter(modelData.module).info.settings_app)
                         : root.settingsRequested(0)
                background: Rectangle {
                    color: trouble.hovered ? Theme.palette.overlayLight : "transparent"
                    border.width: trouble.visualFocus ? Theme.size.focusWidth : 0
                    border.color: Theme.palette.focus
                    Rectangle { width: parent.width; height: 1; color: Theme.palette.borderSubtle }
                }
                contentItem: RowLayout {
                    spacing: Theme.spacing.small
                    LogosIcon {
                        Layout.leftMargin: Theme.spacing.medium
                        Layout.preferredWidth: 14
                        Layout.preferredHeight: 14
                        source: LogosIcons.warning
                        color: Theme.palette.warning
                        brightness: 1
                    }
                    LogosText {
                        objectName: "troubleText"
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        font.pixelSize: Theme.typography.secondaryText
                        text: root.store.reconnect && trouble.modelData.fix === "reconnect" ? "Reconnecting…" : trouble.modelData.text
                    }
                    LogosIcon {
                        Layout.rightMargin: Theme.spacing.small
                        Layout.preferredWidth: 16
                        Layout.preferredHeight: 16
                        source: LogosIcons.arrowRight
                        color: Theme.palette.textSecondary
                        brightness: 1
                    }
                }
            }
        }
    }

    LogosMenu {
        id: listMenu
        objectName: "listMenu"

        LogosMenuItem {
            objectName: "unreadOnly"
            text: (root.store.filter.unread ? "✓ " : "") + "Unread only"
            onTriggered: root.store.filter = { unread: !root.store.filter.unread, account: root.store.filter.account }
        }
        Repeater {
            model: root.accounts.length > 1 ? root.accounts : []
            LogosMenuItem {
                required property var modelData
                readonly property bool on: root.store.filter.account === modelData.key
                text: (on ? "✓ " : "") + "Only " + modelData.label
                onTriggered: root.store.filter = { unread: root.store.filter.unread, account: on ? "" : modelData.key }
            }
        }
        LogosMenuItem {
            objectName: "settingsItem"
            text: "Settings"
            onTriggered: root.settingsRequested(0)
        }
        LogosMenuItem {
            text: "Keyboard shortcuts"
            onTriggered: root.settingsRequested(2)
        }
    }
}
