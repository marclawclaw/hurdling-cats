import QtQuick

import Logos.Controls

// What can be done to a chat from the list or its header.
LogosMenu {
    id: menu

    required property var store
    property var listed: null

    signal rename(var listed)
    signal leave(var listed)

    function show(of, under) {
        listed = of
        popup(under, 0, under.height)
    }

    LogosMenuItem {
        objectName: "pinItem"
        text: menu.listed && menu.listed.mark.pinned ? "Unpin" : "Pin"
        onTriggered: menu.store.setMark(menu.listed, { pinned: !menu.listed.mark.pinned })
    }
    LogosMenuItem {
        objectName: "muteItem"
        text: menu.listed && menu.listed.mark.muted ? "Unmute" : "Mute"
        onTriggered: menu.store.setMark(menu.listed, { muted: !menu.listed.mark.muted })
    }
    LogosMenuItem {
        objectName: "renameItem"
        text: "Rename here..."
        onTriggered: menu.rename(menu.listed)
    }
    LogosMenuItem {
        objectName: "leaveItem"
        text: "Leave..."
        onTriggered: menu.leave(menu.listed)
    }
}
