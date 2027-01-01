import QtQuick

import Logos.Controls

import "logic.js" as Logic

// The menus of a message, once for all the rows of a list.
Item {
    id: root

    required property var store
    required property var timeline
    property var message: null
    readonly property bool open: menu.opened || emojis.opened
    readonly property string openKey: open && message ? message.key : ""

    signal replyRequested(var message)
    signal editRequested(var message)
    signal deleteRequested(var message, var place)
    signal infoRequested(var message)

    function may(what) {
        return !!message && message.can.indexOf(what) >= 0
    }

    function show(of, item, at) {
        message = of
        if (at)
            menu.popup(item, at.x, at.y)
        else
            menu.popupUnder(item)
    }

    function showEmojis(of, item) {
        message = of
        emojis.popupUnder(item)
    }

    function react(of, emoji, on) {
        store.act(timeline.place, { type: "react", key: of.key, emoji: emoji, on: on }, "Couldn't react")
    }

    function copy(text) {
        clipboard.text = text
        clipboard.selectAll()
        clipboard.copy()
        clipboard.text = ""
    }

    // The message is not in the next chat, where its key may name another.
    Connections {
        target: root.timeline
        function onKeyChanged() {
            menu.close()
            emojis.close()
        }
    }

    TextEdit { id: clipboard; visible: false; textFormat: TextEdit.PlainText }

    LogosMenu {
        id: menu
        objectName: "messageMenu"
        MenuEntry {
            objectName: "menuReply"
            offered: root.may("reply")
            text: "Reply"
            onTriggered: root.replyRequested(root.message)
        }
        MenuEntry {
            objectName: "menuThread"
            offered: root.may("thread")
            text: "Reply in thread"
            onTriggered: root.store.openThread(root.message)
        }
        MenuEntry {
            offered: root.may("react")
            text: "React…"
            onTriggered: emojis.popup()
        }
        MenuEntry {
            objectName: "menuCopy"
            offered: !!root.message && Logic.said(root.message.body) !== ""
            text: "Copy text"
            onTriggered: root.copy(Logic.said(root.message.body))
        }
        MenuEntry {
            objectName: "menuSave"
            offered: !!root.message && (Logic.hasPicture(root.message.body) || Logic.hasFile(root.message.body))
            text: "Save as…"
            onTriggered: root.store.saving = { place: root.timeline.place, message: root.message }
        }
        MenuEntry {
            objectName: "menuEdit"
            offered: root.may("edit") && root.message.body.type === "text"
            text: "Edit"
            onTriggered: root.editRequested(root.message)
        }
        MenuEntry {
            objectName: "menuInfo"
            text: "Message info"
            onTriggered: root.infoRequested(root.message)
        }
        MenuEntry {
            objectName: "menuDelete"
            offered: root.may("delete")
            text: "Delete…"
            onTriggered: root.deleteRequested(root.message, root.timeline.place)
        }
    }

    LogosMenu {
        id: emojis
        objectName: "emojiMenu"
        implicitWidth: 72
        Repeater {
            model: ["👍", "❤️", "😂", "🎉", "👋"]
            LogosMenuItem {
                required property string modelData
                text: modelData
                onTriggered: root.react(root.message, modelData, true)
            }
        }
    }
}
