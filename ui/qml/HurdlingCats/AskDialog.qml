import QtQuick

import Logos.Controls

LogosDialog {
    id: root

    property string action: ""
    property var done: null

    function ask(question, detail, action_, done_) {
        title = question
        message = detail
        action = action_
        done = done_
        open()
    }

    preferredWidth: 420

    rightActions: [
        LogosButton {
            text: "Cancel"
            compact: true
            onClicked: root.close()
        },
        LogosButton {
            objectName: "askYes"
            text: root.action
            compact: true
            variant: LogosButton.Variant.Primary
            onClicked: {
                root.close()
                root.done()
            }
        }
    ]
}
