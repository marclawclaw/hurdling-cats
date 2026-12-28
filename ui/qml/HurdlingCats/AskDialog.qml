import QtQuick

import Logos.Controls

LogosWarningDialog {
    id: root

    property string action: ""
    property var done: null

    function ask(question, detail, action_, done_) {
        title = question
        message = detail
        action = action_
        done = done_
        open()
        no.forceActiveFocus()
    }

    focus: true
    preferredWidth: 420

    rightActions: [
        LogosButton {
            id: no
            text: "Cancel"
            compact: true
            onClicked: root.close()
        },
        LogosButton {
            objectName: "askYes"
            text: root.action
            compact: true
            variant: LogosButton.Variant.Primary
            // Once, though it can be pressed again while the dialog goes away.
            onClicked: {
                var act = root.done
                root.done = null
                root.close()
                if (act)
                    act()
            }
        }
    ]
}
