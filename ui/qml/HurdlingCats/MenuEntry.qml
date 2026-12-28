import QtQuick

import Logos.Controls

// A menu item that takes no room while it doesn't apply.
LogosMenuItem {
    property bool offered: true

    visible: offered
    height: offered ? implicitHeight : 0
}
