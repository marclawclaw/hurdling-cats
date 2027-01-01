import QtQuick

import Logos.Controls

import "logic.js" as Logic

// What can be done to a chat, a channel or a space from its row or its header.
LogosMenu {
    id: menu

    required property var store
    property var listed: null
    readonly property var mark: listed ? listed.mark : ({})
    // Null for a space.
    readonly property var chat: listed && listed.conversation || null
    readonly property string state_: chat ? chat.state.type : ""
    readonly property bool inside: state_ !== "invited" && state_ !== "joinable" && !!chat
    readonly property string peer: chat && chat.kind === "direct" && chat.peer || ""

    signal rename(var listed)
    signal details(var listed)
    signal leave(var listed)
    signal copy(string text)

    // Under the item, or at a point of it.
    function show(of, item, at) {
        listed = of
        if (at)
            popup(item, at.x, at.y)
        else
            popupUnder(item)
    }

    MenuEntry {
        objectName: "unreadItem"
        offered: menu.inside
        text: menu.chat && menu.store.isUnread(menu.listed) ? "Mark as read" : "Mark as unread"
        onTriggered: menu.store.isUnread(menu.listed) ? menu.store.markRead(menu.listed) : menu.store.markUnread(menu.listed)
    }
    MenuEntry {
        objectName: "pinItem"
        offered: menu.inside || !menu.chat
        text: menu.mark.pinned ? "Unpin" : "Pin"
        onTriggered: menu.store.setMark(menu.listed, { pinned: !menu.mark.pinned })
    }
    MenuEntry {
        objectName: "muteItem"
        offered: menu.inside || !menu.chat
        text: menu.mark.muted ? "Unmute" : "Mute"
        onTriggered: menu.store.setMark(menu.listed, { muted: !menu.mark.muted })
    }
    MenuEntry {
        objectName: "renameItem"
        text: menu.peer ? "Name this person…" : "Rename for me…"
        onTriggered: menu.rename(menu.listed)
    }
    MenuEntry {
        offered: menu.peer !== ""
        text: "Copy address"
        onTriggered: menu.copy(menu.peer)
    }
    MenuEntry {
        objectName: "detailsItem"
        offered: !!menu.chat
        text: "Details"
        onTriggered: menu.details(menu.listed)
    }
    MenuEntry {
        objectName: "leaveItem"
        offered: menu.inside && Logic.canLeave(menu.listed)
        text: menu.chat ? Logic.leaveLabel(menu.listed) : ""
        onTriggered: menu.leave(menu.listed)
    }
}
