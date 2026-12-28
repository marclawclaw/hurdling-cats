import QtQuick

import Logos.Controls

import "logic.js" as Logic

// Gives a local name, to a person or to anything else that has one.
LogosDialog {
    id: root

    property var save: null

    function _ask(value, own, done) {
        field.text = value || ""
        field.placeholderText = own
        save = done
        open()
        field.textInput.forceActiveFocus()
        field.textInput.selectAll()
    }

    // `of` is a chat, a channel or a space as the hub lists it.
    function ask(store, of) {
        var peer = of.conversation && of.conversation.kind === "direct" && of.conversation.peer
        if (peer)
            return askPerson(store, of.place.module, { address: peer, name: of.conversation.name }, of.mark.name)
        title = "Rename for me"
        message = "Only you see it. Leave it empty to use its own name."
        _ask(of.mark.name, Logic.clean(of.space ? of.space.name : of.conversation.name),
             function (name) { store.setMark(of, { name: name || null }) })
    }

    function askPerson(store, module, person, given) {
        title = "Name this person"
        message = "Only you see it. Leave it empty to use their own name or address."
        _ask(given, Logic.clean(person.name) || Logic.short(person.address),
             function (name) { store.namePerson(module, person.address, name) })
    }

    function _done() {
        save(field.text.trim())
        close()
    }

    focus: true
    preferredWidth: 420

    body: LogosTextField {
        id: field
        objectName: "renameField"
        Keys.onReturnPressed: root._done()
        Keys.onEnterPressed: root._done()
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
            onClicked: root._done()
        }
    ]
}
