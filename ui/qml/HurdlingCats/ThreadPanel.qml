import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// A thread: the message it hangs from, the replies, and a composer of its own.
ColumnLayout {
    id: root

    required property var store
    readonly property var place: store.selected
    readonly property var adapter: place ? store.adapter(place.module) : null

    signal deleteRequested(var message, var place)
    signal infoRequested(var message, var place)

    function focusComposer() {
        composer.focusField()
    }

    spacing: 0

    LogosText {
        Layout.fillWidth: true
        Layout.margins: Theme.spacing.medium
        Layout.leftMargin: Theme.spacing.large
        Layout.bottomMargin: 0
        text: root.store.titled ? Logic.title(root.store.titled) : ""
        elide: Text.ElideRight
        color: Theme.palette.textSecondary
        font.pixelSize: Theme.typography.secondaryText
    }

    // A long message scrolls, to leave the replies their room.
    Flickable {
        objectName: "threadParent"
        Layout.fillWidth: true
        Layout.preferredHeight: Math.min(contentHeight, root.height * 0.35)
        contentHeight: parentLoader.height + Theme.spacing.small
        boundsBehavior: Flickable.StopAtBounds
        clip: true
        LogosScrollBar.vertical: LogosScrollBar {}
        Loader {
            id: parentLoader
            width: parent.width
            active: !!root.store.threadParent
            sourceComponent: MessageRow {
                store: root.store
                timeline: root.store.main
                gutter: replies.gutter
                row: ({ type: "message", key: "parent", last: "", day: "", isNew: false, first: true, newestMine: false,
                        message: root.store.threadParent })
            }
        }
    }
    Rectangle {
        Layout.fillWidth: true
        Layout.preferredHeight: 1
        color: Theme.palette.borderSubtle
    }
    StatusLine {
        Layout.fillWidth: true
        visible: root.store.thread.error !== ""
        severity: "error"
        text: "Couldn't read the replies. " + Logic.clean(root.store.thread.error)
        action: "Try again"
        onActivated: root.store.thread.refresh()
    }
    MessageList {
        id: replies
        Layout.fillWidth: true
        Layout.fillHeight: true
        store: root.store
        timeline: root.store.thread
        emptyText: "No replies yet"
        startText: ""
        onReplyRequested: function (message) { composer.reply(message) }
        onEditRequested: function (message) { composer.edit(message) }
        onDeleteRequested: function (message, place) { root.deleteRequested(message, place) }
        onInfoRequested: function (message) { root.infoRequested(message, root.store.thread.place) }
        onLeaving: composer.focusField()
    }
    Composer {
        id: composer
        objectName: "threadComposer"
        Layout.fillWidth: true
        Layout.margins: Theme.spacing.medium
        Layout.leftMargin: Theme.spacing.large
        Layout.rightMargin: Theme.spacing.large
        Layout.topMargin: Theme.spacing.tiny
        visible: !!root.store.current && root.store.current.conversation.state.type === "joined"
        enabled: !!root.adapter && root.adapter.state === "running"
        store: root.store
        timeline: root.store.thread
        purpose: "Reply in thread"
        onLeftUp: replies.focusNewest()
    }
}
