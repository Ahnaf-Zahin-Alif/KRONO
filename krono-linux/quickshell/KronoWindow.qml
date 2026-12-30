import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import Quickshell.Wayland

PanelWindow {
    id: kronoWindow

    property bool open: false
    property string tab: "today" // "today" | "all" | "recent"
    property string loadedScope: "today"
    property bool loading: false
    property bool _pendingRefresh: false
    property string errorText: ""

    property bool daemonActive: false
    property int totalSec: 0
    property string totalDuration: "0s"
    property int loadedAt: 0
    property var apps: []
    property var recent: []

    readonly property string kronoBin: Quickshell.env("HOME") + "/.local/bin/krono-linux"
    readonly property string activeScope: tab === "all" ? "all" : (tab === "recent" ? loadedScope : "today")
    readonly property bool checkingDaemon: loadedAt === 0 && loading

    function formatRelativeAge(nowSec, eventSec) {
        const d = Math.max(0, (nowSec || 0) - (eventSec || 0))
        if (d < 10) return "just now"
        if (d < 60) return d + "s ago"
        if (d < 3600) return Math.floor(d / 60) + "m ago"
        if (d < 86400) return Math.floor(d / 3600) + "h ago"
        return Math.floor(d / 86400) + "d ago"
    }

    function appShare(sec) {
        if (totalSec <= 0 || sec <= 0) return 0
        return Math.min(1, Math.max(0, sec / totalSec))
    }

    function applyListModel(listView, nextModel, assignFn) {
        const savedY = listView.contentY
        assignFn(nextModel)
        Qt.callLater(() => {
            const maxY = Math.max(0, listView.contentHeight - listView.height)
            listView.contentY = Math.min(Math.max(0, savedY), maxY)
        })
    }

    function refresh() {
        if (fetchProc.running) {
            _pendingRefresh = true
            return
        }
        errorText = ""
        loading = true
        const args = [kronoBin, "summary", "--json"]
        if (activeScope === "today") args.push("--today")
        fetchProc.command = args
        fetchProc.running = true
    }

    onOpenChanged: {
        if (open) refresh()
    }

    onTabChanged: {
        if (open && tab !== "recent" && activeScope !== loadedScope) refresh()
    }

    anchors {
        top: true
        bottom: true
        left: true
        right: true
    }

    exclusionMode: ExclusionMode.Ignore
    color: "transparent"
    visible: open || card.opacity > 0.01

    WlrLayershell.namespace: "qs-krono"
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: open ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None

    mask: Region {
        item: open ? backdrop : null
    }

    GlobalShortcut {
        appid: "quickshell"
        name: "krono"
        description: "Toggle KRONO Activity Tracker"
        onPressed: kronoWindow.open = !kronoWindow.open
    }

    HyprlandFocusGrab {
        windows: [kronoWindow]
        active: kronoWindow.open
        onCleared: kronoWindow.open = false
    }

    Timer {
        interval: 10000
        repeat: true
        running: kronoWindow.open
        onTriggered: kronoWindow.refresh()
    }

    Process {
        id: fetchProc

        stdout: StdioCollector {
            id: stdoutCollector
            onStreamFinished: {
                if (kronoWindow._pendingRefresh) return
                const raw = stdoutCollector.text.trim()
                if (raw.length === 0) return
                try {
                    const data = JSON.parse(raw)
                    kronoWindow.loadedScope = data.scope === "all" ? "all" : "today"
                    kronoWindow.daemonActive = !!data.daemon_active
                    kronoWindow.totalSec = data.total_sec || 0
                    kronoWindow.totalDuration = data.total_duration || "0s"
                    kronoWindow.loadedAt = data.loaded_at || 0
                    const nextApps = Array.isArray(data.apps) ? data.apps : []
                    const nextRecent = Array.isArray(data.recent) ? data.recent : []
                    kronoWindow.applyListModel(appList, nextApps, m => { kronoWindow.apps = m })
                    kronoWindow.applyListModel(recentList, nextRecent, m => { kronoWindow.recent = m })
                    kronoWindow.errorText = ""
                } catch (e) {
                    kronoWindow.errorText = "Failed to parse krono-linux JSON"
                }
            }
        }

        stderr: StdioCollector {
            id: stderrCollector
        }

        onRunningChanged: {
            if (!running) {
                Qt.callLater(() => {
                    if (!fetchProc.running && kronoWindow.loading) {
                        kronoWindow.loading = false
                        kronoWindow._pendingRefresh = false
                        const detail = stderrCollector.text.trim()
                        kronoWindow.errorText = detail.length > 0 ? detail : ("Failed to start " + kronoWindow.kronoBin)
                    }
                })
            }
        }

        onExited: exitCode => {
            kronoWindow.loading = false
            if (kronoWindow._pendingRefresh) {
                kronoWindow._pendingRefresh = false
                kronoWindow.refresh()
                return
            }
            if (exitCode !== 0) {
                const detail = stderrCollector.text.trim()
                kronoWindow.errorText = detail.length > 0 ? detail : ("krono-linux exited with code " + exitCode)
            }
        }
    }

    Rectangle {
        id: backdrop
        anchors.fill: parent
        color: kronoWindow.open ? "#55000000" : "transparent"
        Behavior on color { ColorAnimation { duration: 160 } }

        MouseArea {
            anchors.fill: parent
            onClicked: kronoWindow.open = false
        }
    }

    Rectangle {
        id: card
        anchors.centerIn: parent
        width: 740
        height: 490
        radius: Theme.islandRadius
        color: Theme.bgIsland
        border.color: Theme.borderStrong
        border.width: 1
        clip: true

        opacity: kronoWindow.open ? 1 : 0
        scale: kronoWindow.open ? 1.0 : 0.94

        Behavior on opacity { NumberAnimation { duration: 150; easing.type: Easing.OutCubic } }
        Behavior on scale {
            NumberAnimation {
                duration: 210
                easing.type: kronoWindow.open ? Easing.OutBack : Easing.InCubic
                easing.overshoot: 0.65
            }
        }
        Behavior on color { ColorAnimation { duration: 220 } }
        Behavior on border.color { ColorAnimation { duration: 220 } }

        focus: kronoWindow.open
        Keys.onEscapePressed: kronoWindow.open = false

        MouseArea { anchors.fill: parent }

        RowLayout {
            anchors.fill: parent
            spacing: 0

            // Left sidebar matching SettingsWindow.qml
            Rectangle {
                Layout.preferredWidth: 196
                Layout.fillHeight: true
                color: Theme.surface

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 14
                    spacing: 6

                    Text {
                        text: "KRONO"
                        color: Theme.text
                        font.family: Theme.displayFont
                        font.pixelSize: 18
                        font.bold: true
                        Layout.bottomMargin: 8
                        Layout.leftMargin: 6
                    }

                    Repeater {
                        model: [
                            { id: "today",  label: "Today",    icon: "󰃭" },
                            { id: "all",    label: "All Time", icon: "󰅐" },
                            { id: "recent", label: "Recent",   icon: "󰋚" }
                        ]

                        Rectangle {
                            required property var modelData
                            readonly property bool active: kronoWindow.tab === modelData.id

                            Layout.fillWidth: true
                            height: 40
                            radius: 12
                            color: active ? Theme.surfaceActive : (navMouse.containsMouse ? Theme.surfaceHover : "transparent")

                            RowLayout {
                                anchors.fill: parent
                                anchors.leftMargin: 10
                                anchors.rightMargin: 10
                                spacing: 10

                                Text {
                                    text: modelData.icon
                                    font.family: Theme.iconFont
                                    font.pixelSize: 14
                                    color: active ? Theme.accent : Theme.textMuted
                                }

                                Text {
                                    text: modelData.label
                                    color: active ? Theme.text : Theme.textMuted
                                    font.family: Theme.fontFamily
                                    font.pixelSize: Theme.fontSize
                                    font.bold: active
                                    Layout.fillWidth: true
                                }
                            }

                            MouseArea {
                                id: navMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: kronoWindow.tab = modelData.id
                            }
                        }
                    }

                    Item { Layout.fillHeight: true }

                    Rectangle {
                        Layout.fillWidth: true
                        height: 30
                        radius: 10
                        color: Theme.bgIsland
                        border.color: kronoWindow.checkingDaemon ? Theme.borderStrong : (kronoWindow.daemonActive ? Theme.accent : Theme.danger)
                        border.width: 1

                        RowLayout {
                            anchors.centerIn: parent
                            spacing: 6

                            Rectangle {
                                visible: !kronoWindow.checkingDaemon
                                width: 6
                                height: 6
                                radius: 3
                                color: kronoWindow.daemonActive ? Theme.accent : Theme.danger
                            }

                            Text {
                                text: kronoWindow.checkingDaemon ? "checking…" : (kronoWindow.daemonActive ? "daemon active" : "daemon stopped")
                                color: kronoWindow.checkingDaemon ? Theme.textMuted : (kronoWindow.daemonActive ? Theme.accent : Theme.danger)
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSizeSmall
                            }
                        }
                    }
                }
            }

            // Main content pane
            ColumnLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.margins: 18
                spacing: 14

                // Header
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10

                    ColumnLayout {
                        spacing: 2

                        Text {
                            text: kronoWindow.tab === "recent"
                                ? ("RECENT · " + (kronoWindow.loadedScope === "all" ? "ALL TIME" : "TODAY"))
                                : (kronoWindow.loadedScope === "all" ? "ALL TIME" : "TODAY")
                            color: Theme.textMuted
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSizeXs
                            font.bold: true
                        }

                        Text {
                            text: kronoWindow.totalDuration
                            color: Theme.text
                            font.family: Theme.displayFont
                            font.pixelSize: 28
                            font.bold: true
                        }
                    }

                    Item { Layout.fillWidth: true }

                    Rectangle {
                        Layout.preferredWidth: 34
                        Layout.preferredHeight: 34
                        Layout.alignment: Qt.AlignVCenter
                        radius: 17
                        color: refreshMouse.containsMouse ? Theme.surfaceHover : Theme.surface
                        border.color: Theme.border
                        border.width: 1

                        Text {
                            anchors.centerIn: parent
                            text: "󰑐"
                            font.family: Theme.iconFont
                            font.pixelSize: 15
                            color: kronoWindow.loading ? Theme.accent : Theme.text
                        }

                        MouseArea {
                            id: refreshMouse
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: kronoWindow.refresh()
                        }
                    }

                    Rectangle {
                        Layout.preferredWidth: 34
                        Layout.preferredHeight: 34
                        Layout.alignment: Qt.AlignVCenter
                        radius: 17
                        color: closeMouse.containsMouse ? Theme.surfaceHover : Theme.surface
                        border.color: Theme.border
                        border.width: 1

                        Text {
                            anchors.centerIn: parent
                            text: "󰅖"
                            font.family: Theme.iconFont
                            font.pixelSize: 15
                            color: Theme.textMuted
                        }

                        MouseArea {
                            id: closeMouse
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: kronoWindow.open = false
                        }
                    }
                }

                // Error banner
                Rectangle {
                    visible: kronoWindow.errorText.length > 0
                    Layout.fillWidth: true
                    implicitHeight: errLabel.implicitHeight + 14
                    radius: 10
                    color: Theme.surface
                    border.color: Theme.danger
                    border.width: 1

                    Text {
                        id: errLabel
                        anchors.fill: parent
                        anchors.margins: 7
                        text: kronoWindow.errorText
                        color: Theme.danger
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeSmall
                        wrapMode: Text.Wrap
                    }
                }

                // App usage view (Today / All Time)
                ListView {
                    id: appList
                    visible: kronoWindow.tab !== "recent"
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    spacing: 10
                    model: kronoWindow.apps

                    delegate: Rectangle {
                        required property var modelData
                        width: appList.width
                        height: 54
                        radius: Theme.pillRadius
                        color: Theme.surface
                        border.color: Theme.border
                        border.width: 1

                        readonly property real share: kronoWindow.appShare(modelData.total_sec)
                        readonly property int pct: Math.round(share * 100)

                        ColumnLayout {
                            anchors.fill: parent
                            anchors.leftMargin: 14
                            anchors.rightMargin: 14
                            anchors.topMargin: 9
                            anchors.bottomMargin: 9
                            spacing: 6

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: 8

                                Text {
                                    text: modelData.raw_app_id || "unknown"
                                    color: Theme.text
                                    font.family: Theme.fontFamily
                                    font.pixelSize: Theme.fontSize
                                    font.bold: true
                                    elide: Text.ElideRight
                                    Layout.fillWidth: true
                                }

                                Text {
                                    text: pct + "% · " + (modelData.duration || "0s") + " · " + (modelData.session_count || 0) + " sess"
                                    color: Theme.textMuted
                                    font.family: Theme.fontFamily
                                    font.pixelSize: Theme.fontSizeSmall
                                }
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                height: 6
                                radius: 3
                                color: Theme.bgIsland

                                Rectangle {
                                    height: parent.height
                                    radius: 3
                                    color: Theme.accent
                                    width: Math.max(share > 0 ? 4 : 0, parent.width * share)
                                    Behavior on width { NumberAnimation { duration: 180; easing.type: Easing.OutCubic } }
                                }
                            }
                        }
                    }

                    Text {
                        anchors.centerIn: parent
                        visible: appList.count === 0 && !kronoWindow.loading
                        text: "No active app sessions recorded yet."
                        color: Theme.textMuted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSize
                    }
                }

                // Recent sessions view
                ListView {
                    id: recentList
                    visible: kronoWindow.tab === "recent"
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    spacing: 8
                    model: kronoWindow.recent

                    delegate: Rectangle {
                        required property var modelData
                        width: recentList.width
                        height: 48
                        radius: 12
                        color: Theme.surface
                        border.color: Theme.border
                        border.width: 1

                        readonly property string tag: !modelData.is_finalized ? "live" : (modelData.is_idle ? "idle" : "done")

                        RowLayout {
                            anchors.fill: parent
                            anchors.leftMargin: 12
                            anchors.rightMargin: 12
                            spacing: 10

                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: 1

                                Text {
                                    text: modelData.raw_app_id || "unknown"
                                    color: Theme.text
                                    font.family: Theme.fontFamily
                                    font.pixelSize: Theme.fontSize
                                    font.bold: true
                                    elide: Text.ElideRight
                                    Layout.fillWidth: true
                                }

                                Text {
                                    visible: text.length > 0
                                    text: modelData.window_title || ""
                                    color: Theme.textMuted
                                    font.family: Theme.fontFamily
                                    font.pixelSize: Theme.fontSizeXs
                                    elide: Text.ElideRight
                                    Layout.fillWidth: true
                                }
                            }

                            Text {
                                text: tag
                                color: tag === "live" ? Theme.accent : Theme.textMuted
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSizeXs
                                horizontalAlignment: Text.AlignRight
                            }

                            Text {
                                text: modelData.duration || "0s"
                                color: Theme.text
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSizeSmall
                                horizontalAlignment: Text.AlignRight
                            }

                            Text {
                                text: kronoWindow.formatRelativeAge(kronoWindow.loadedAt, modelData.ended_at)
                                color: Theme.textMuted
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSizeXs
                                Layout.preferredWidth: 52
                                horizontalAlignment: Text.AlignRight
                            }
                        }
                    }

                    Text {
                        anchors.centerIn: parent
                        visible: recentList.count === 0 && !kronoWindow.loading
                        text: "No sessions recorded yet."
                        color: Theme.textMuted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSize
                    }
                }
            }
        }
    }
}
