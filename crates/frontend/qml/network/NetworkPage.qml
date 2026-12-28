import QtQuick
import QtQuick.Layouts
import PluSystemMonitor

// The network: a map of where traffic goes, and who sends and receives how
// much. Picking an app narrows the map to it, picking a place the list.
Item {
    id: root

    required property Monitor monitor
    /// `prefs.network`: connections, sort, descending, homes.
    property var settings: ({})
    property string selectedOwner
    property string selectedPlace
    /// On screen, or about to be.
    property bool active: false

    signal settingsEdited(var settings)
    signal failed(string message)

    // Daemons before protocol 10 don't know about connections.
    readonly property bool supported: !monitor.connected || monitor.daemonVersion >= 10
    /// Too narrow for the buttons' names.
    readonly property bool compact: width < 560
    readonly property bool usable: supported && monitor.networkProblem === ""

    property var map: ({})
    property var summary: ({})
    readonly property var download: { monitor.revision; return source("network.download") }
    readonly property var upload: { monitor.revision; return source("network.upload") }

    function source(id) {
        return Sources.read(monitor, [id])[0]
    }

    function update(patch) {
        settingsEdited(Object.assign({}, settings, patch))
    }

    function reload() {
        if (!active)
            return
        map = JSON.parse(monitor.networkMap(selectedOwner))
        summary = JSON.parse(monitor.networkSummary())
        rows.refresh()
    }

    function select(owner, place) {
        selectedOwner = owner
        selectedPlace = place
        reload()
    }

    function zoomToTraffic() {
        worldMap.showPlaces()
    }

    function openMapSettings() {
        mapSettings.open()
    }

    // Every machine has a place of its own.
    function applyHome() {
        const home = (settings.homes ?? {})[monitor.fingerprint]
        if (home)
            monitor.setHome(home.latitude, home.longitude)
        else
            monitor.unsetHome()
    }

    function saveHome(home) {
        const homes = Object.assign({}, settings.homes)
        if (home)
            homes[monitor.fingerprint] = home
        else
            delete homes[monitor.fingerprint]
        update({ homes: homes })
        applyHome()
    }

    onActiveChanged: {
        if (active) {
            Geography.prepare()
            reload()
        }
    }
    Component.onCompleted: {
        if (monitor.connected)
            applyHome()
        if (active) {
            Geography.prepare()
            reload()
        }
    }

    NetworkModel {
        id: rows

        monitor: root.monitor
        active: root.active
        connections: root.settings.connections ?? false
        sortKey: root.settings.sort ?? "download"
        descending: root.settings.descending ?? true
        filter: search.text
        place: root.selectedPlace

        onSortKeyChanged: if (sortKey !== root.settings.sort) root.update({ sort: sortKey })
        onDescendingChanged: if (descending !== root.settings.descending) root.update({ descending: descending })
    }

    Connections {
        target: root.monitor
        function onNetworkUpdated() { root.reload() }
        function onAssetsChanged() { rows.refresh() }
        function onConnectedChanged() {
            if (root.monitor.connected)
                root.applyHome()
            else
                root.select("", "")
        }
    }
    Connections {
        target: Geography
        function onPlacesChanged() {
            // Places have other keys now.
            root.selectedPlace = ""
            root.monitor.relocateNetwork()
        }
        function onFailed(message) { root.failed(message) }
    }

    component Readout: Column {
        id: readout

        property string label
        property string symbol
        property color tint
        property var reading

        spacing: 0

        Row {
            spacing: 4

            MaterialSymbol {
                anchors.verticalCenter: parent.verticalCenter
                text: readout.symbol
                iconSize: 16
                weight: 600
                color: readout.tint
            }
            StyledText {
                anchors.verticalCenter: parent.verticalCenter
                text: readout.label
                color: Appearance.colors.onSurfaceVariant
                font.pixelSize: Appearance.fontSize.smaller
                font.weight: Font.DemiBold
            }
        }
        TitleText {
            text: readout.reading.available ? readout.reading.text : "—"
            color: readout.tint
            font.pixelSize: Appearance.fontSize.huge
            tabularNumbers: true
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: Appearance.sizes.pageMargin - 8
        anchors.rightMargin: Appearance.sizes.pageMargin - 8
        anchors.bottomMargin: 8
        spacing: 12
        visible: root.usable

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredHeight: 11
            Layout.leftMargin: 8
            Layout.rightMargin: 8
            Layout.minimumHeight: 200

            Rectangle {
                anchors.fill: parent
                radius: Appearance.rounding.large
                color: Appearance.colors.layer2
            }

            NetworkMap {
                id: worldMap

                anchors.fill: parent
                anchors.margins: 1
                map: root.map
                selectedPlace: root.selectedPlace
                onPlaceSelected: key => root.select("", key)
                onHomeChosen: (latitude, longitude) => {
                    choosingHome = false
                    root.saveHome({ latitude: latitude, longitude: longitude })
                }
                onHomeCancelled: choosingHome = false
            }

            CornerCaps {
                anchors.fill: parent
                radius: Appearance.rounding.large
                color: Appearance.colors.layer1
            }

            Column {
                x: 18
                y: 14
                spacing: 6

                Readout {
                    label: qsTr("Download")
                    symbol: "arrow_downward"
                    tint: Appearance.colors.network
                    reading: root.download
                }
                Readout {
                    label: qsTr("Upload")
                    symbol: "arrow_upward"
                    tint: Appearance.colors.swap
                    reading: root.upload
                }
            }

            Item {
                id: recent

                readonly property real peak: Math.max(10240, ...root.download.history, ...root.upload.history) * 1.15

                x: 18
                anchors.bottom: parent.bottom
                anchors.bottomMargin: 16
                width: 190
                height: 56
                visible: parent.height > 260

                LiveGraph {
                    anchors.fill: parent
                    values: root.download.history
                    maxValue: recent.peak
                    interval: root.monitor.intervalMs
                    color: Appearance.colors.network
                    showGrid: false
                }
                LiveGraph {
                    anchors.fill: parent
                    values: root.upload.history
                    maxValue: recent.peak
                    interval: root.monitor.intervalMs
                    color: Appearance.colors.swap
                    showGrid: false
                    fillOpacity: 0.5
                }
            }

            Column {
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: 12
                spacing: 6

                IconButton {
                    variant: IconButton.Tonal
                    symbol: "public"
                    size: 36
                    iconSize: 20
                    tooltip: qsTr("Map Settings")
                    onClicked: mapSettings.open()

                    MapSettings {
                        id: mapSettings
                        x: -width - 8
                        y: parent.height - height
                        margins: 12
                        home: root.map.home ?? null
                        onChooseHomeRequested: worldMap.choosingHome = true
                        onResetHomeRequested: root.saveHome(null)
                    }
                }
                IconButton {
                    variant: IconButton.Tonal
                    symbol: worldMap.zoom > 1.01 ? "zoom_out_map" : "center_focus_strong"
                    size: 36
                    iconSize: 20
                    tooltip: worldMap.zoom > 1.01 ? qsTr("Whole World") : qsTr("Zoom to Traffic")
                    onClicked: worldMap.zoom > 1.01 ? worldMap.showAll() : worldMap.showPlaces()
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 8
            Layout.rightMargin: 8
            spacing: 12

            SearchField {
                id: search
                Layout.preferredWidth: 280
                Layout.fillWidth: true
                Layout.minimumWidth: 100
                Layout.maximumWidth: 280
                placeholder: qsTr("Search app, country, network")
            }

            SegmentedControl {
                currentIndex: rows.connections ? 1 : 0
                segments: [
                    Segment { text: root.compact ? "" : qsTr("Apps"); symbol: "apps"; tooltip: root.compact ? qsTr("Apps") : "" },
                    Segment { text: root.compact ? "" : qsTr("Connections"); symbol: "lan"; tooltip: root.compact ? qsTr("Connections") : "" }
                ]
                onActivated: index => root.update({ connections: index === 1 })
            }

            TextButton {
                visible: root.selectedPlace !== ""
                Layout.maximumWidth: 220
                variant: TextButton.Tonal
                symbol: "close"
                text: worldMap.placeByKey[root.selectedPlace]?.name.split(",")[0] ?? qsTr("Place")
                tooltip: qsTr("Show every place again")
                onClicked: root.select("", "")
            }

            Item {
                Layout.fillWidth: true
            }

            StyledText {
                visible: root.width > (root.selectedPlace === "" ? 640 : 820)
                text: {
                    const connections = root.summary.connections ?? 0
                    const countries = root.summary.countries ?? 0
                    return (connections === 1 ? qsTr("1 connection") : qsTr("%1 connections").arg(connections)) + " · "
                         + (countries === 1 ? qsTr("1 country") : qsTr("%1 countries").arg(countries))
                }
                color: Appearance.colors.onSurfaceVariant
                font.pixelSize: Appearance.fontSize.smallie
                tabularNumbers: true

                HoverHandler {
                    id: summaryHover
                }
                Loader {
                    anchors.fill: parent
                    active: summaryHover.hovered
                    sourceComponent: StyledToolTip {
                        visible: true
                        text: {
                            const lines = [qsTr("↓ %1   ↑ %2 in the %3 the daemon has watched")
                                .arg(Format.bytes(root.summary.received ?? 0)).arg(Format.bytes(root.summary.sent ?? 0))
                                .arg(Format.duration(Date.now() - (root.summary.sinceMs ?? Date.now())))]
                            if (root.summary.unlisted > 0)
                                lines.push(qsTr("%1 more connections aren't listed").arg(root.summary.unlisted))
                            if (root.map.nowhere > 0)
                                lines.push(qsTr("%1 lead somewhere unknown").arg(root.map.nowhere))
                            return lines.join("\n")
                        }
                    }
                }
            }
        }

        NetworkList {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredHeight: 10
            Layout.minimumHeight: 120
            rows: rows
            selectedOwner: root.selectedOwner
            waiting: !root.monitor.connected || !(root.summary.sinceMs > 0)
            onOwnerSelected: key => root.select(key, key ? "" : root.selectedPlace)
        }
    }

    EmptyState {
        anchors.centerIn: parent
        visible: !root.usable
        symbol: root.supported ? "link_off" : "system_update"
        title: root.supported ? qsTr("Can't Look at Connections") : qsTr("The Daemon Is Too Old")
        description: root.supported ? root.monitor.networkProblem
                                    : qsTr("The daemon on %1 doesn't report connections yet. Update it to see its network here.").arg(root.monitor.hostname)
    }
}
