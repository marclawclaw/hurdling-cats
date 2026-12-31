import QtQuick

import Logos.Controls

// The mark beside the words for a state.
LogosIcon {
    // One of Icons, or "".
    property string name: ""
    property int size: 12

    implicitWidth: size
    implicitHeight: size
    source: name ? Icons[name] : ""
    // Of the design system's, one is black and one grey, and only white takes a colour as it is.
    brightness: name === "warning" ? 1 : name === "trash" ? 0.4 : 0
}
