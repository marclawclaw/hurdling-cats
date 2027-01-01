import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// Changes a group's own name, for everybody in it, where the adapter says that we may.
ColumnLayout {
    id: root

    required property var store
    property var listed: null
    readonly property var chat: listed ? listed.conversation : ({})
    property bool editing: false
    readonly property bool busy: !!listed && store.changing(listed.place, "rename").length > 0
    readonly property string typed: field.text.trim()

    function _begin() {
        field.text = Logic.clean(chat.name)
        editing = true
        field.textInput.forceActiveFocus()
        field.textInput.selectAll()
    }

    function _save() {
        if (busy || typed === "")
            return
        if (typed === Logic.clean(chat.name))
            editing = false
        else
            store.manage(listed.place, { type: "rename", name: typed }, "Couldn't rename it")
    }

    // What was typed stays after a failure.
    Connections {
        target: root.store
        function onManaged(key, change, ok) {
            if (ok && change.type === "rename" && root.listed && key === Logic.key(root.listed.place))
                root.editing = false
        }
    }

    visible: Logic.can(chat, "rename") || editing
    spacing: Theme.spacing.small

    LogosLink {
        objectName: "groupRename"
        visible: !root.editing
        text: "Rename for everyone"
        onActivated: root._begin()
    }
    LogosTextField {
        id: field
        objectName: "groupNameField"
        visible: root.editing
        enabled: !root.busy
        Layout.fillWidth: true
        placeholderText: "Name for everyone"
        Accessible.name: placeholderText
        Keys.onReturnPressed: root._save()
        Keys.onEnterPressed: root._save()
        Keys.onEscapePressed: root.editing = false
    }
    RowLayout {
        visible: root.editing
        spacing: Theme.spacing.small
        LogosButton {
            objectName: "groupNameSave"
            text: root.busy ? "Renaming…" : "Save"
            compact: true
            variant: LogosButton.Variant.Primary
            enabled: !root.busy && root.typed !== ""
            onClicked: root._save()
        }
        LogosButton {
            objectName: "groupNameCancel"
            text: "Cancel"
            compact: true
            enabled: !root.busy
            onClicked: root.editing = false
        }
    }
}
