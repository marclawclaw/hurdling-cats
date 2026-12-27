import QtQuick

import Logos.Controls

import "logic.js" as Logic

LogosDialog {
    id: root

    required property var store
    property var listed: null

    function ask(of) {
        listed = of
        field.text = of.mark.name || ""
        open()
        field.forceActiveFocus()
    }

    function save() {
        store.setMark(listed, { name: field.text.trim() || null })
        close()
    }

    title: "Rename here"
    message: "Only you see this name. Leave it empty to use the chat's own."
    preferredWidth: 420

    body: LogosTextField {
        id: field
        objectName: "renameField"
        placeholderText: root.listed ? Logic.clean(root.listed.conversation.name) : ""
        Keys.onReturnPressed: root.save()
    }

    rightActions: [
        LogosButton {
            text: "Cancel"
            compact: true
            onClicked: root.close()
        },
        LogosButton {
            objectName: "renameSave"
            text: "Save"
            compact: true
            variant: LogosButton.Variant.Primary
            onClicked: root.save()
        }
    ]
}
