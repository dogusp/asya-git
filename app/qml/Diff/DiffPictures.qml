pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// A picture before and after, in one of four ways. `before` and `after` are names of the image provider "changed"; empty for a side without one.
FocusScope {
    id: pictures

    enum Way { Beside, Swipe, Onion, Difference }

    property string before
    property string after
    property string beforeSize
    property string afterSize
    property int way: DiffPictures.Beside

    readonly property bool hasBoth: before.length > 0 && after.length > 0
    readonly property int shownWay: hasBoth ? way : DiffPictures.Beside
    readonly property bool hasSlider: shownWay === DiffPictures.Swipe || shownWay === DiffPictures.Onion

    function address(name: string): string {
        return name.length > 0 ? "image://changed/" + name : ""
    }
    function words(image: Image, size: string): string {
        return image.status === Image.Error ? "It can't be shown · " + size
            : image.status === Image.Ready ? image.implicitWidth + " × " + image.implicitHeight + " · " + size : size
    }

    component Picture: Image {
        asynchronous: true
        cache: false
        fillMode: Image.PreserveAspectFit
        // Small ones stay as they are.
        width: Math.min(implicitWidth, parent.width)
        height: Math.min(implicitHeight, parent.height)
    }
    component Side: Item {
        id: side

        property alias source: picture.source
        property string title
        property string size
        property color frame

        Item {
            id: room

            anchors { left: parent.left; right: parent.right; top: parent.top; bottom: below.top; bottomMargin: Theme.space10 }

            Picture {
                id: picture

                anchors.centerIn: parent
                Accessible.role: Accessible.Graphic
                Accessible.name: side.title
            }
            Rectangle {
                anchors.centerIn: picture
                width: picture.paintedWidth + 2 * border.width
                height: picture.paintedHeight + 2 * border.width
                visible: picture.status === Image.Ready
                color: Theme.none
                border.width: Theme.dropLine
                border.color: side.frame
            }
        }
        Column {
            id: below

            anchors { left: parent.left; right: parent.right; bottom: parent.bottom }

            Label {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                weight: Theme.weightSemiBold
                text: side.title
            }
            Label {
                objectName: "pictureWords"
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                textStyle: Label.Sm
                tone: Label.Muted
                text: pictures.words(picture, side.size)
            }
        }
    }

    Tabs {
        id: ways

        objectName: "pictureWays"
        anchors { left: parent.left; right: parent.right; top: parent.top }
        visible: pictures.hasBoth
        height: visible ? implicitHeight : 0
        focus: true
        name: "How the pictures are compared"
        tabs: [{ text: "Side by side" }, { text: "Swipe" }, { text: "Onion skin" }, { text: "Difference" }]
        currentIndex: pictures.way
        onAsked: (index) => pictures.way = index
    }
    Item {
        id: stage

        anchors { left: parent.left; right: parent.right; top: ways.bottom; bottom: parent.bottom; margins: Theme.space16 }

        Side {
            objectName: "pictureBefore"
            visible: pictures.shownWay === DiffPictures.Beside && pictures.before.length > 0
            width: pictures.after.length > 0 ? Math.floor((parent.width - Theme.space16) / 2) : parent.width
            height: parent.height
            source: pictures.address(pictures.before)
            title: pictures.after.length > 0 ? "Before" : "Deleted"
            size: pictures.beforeSize
            frame: Theme.negative
        }
        Side {
            objectName: "pictureAfter"
            visible: pictures.shownWay === DiffPictures.Beside && pictures.after.length > 0
            anchors.right: parent.right
            width: pictures.before.length > 0 ? Math.floor((parent.width - Theme.space16) / 2) : parent.width
            height: parent.height
            source: pictures.address(pictures.after)
            title: pictures.before.length > 0 ? "After" : "Added"
            size: pictures.afterSize
            frame: Theme.positive
        }

        // Both on one another, in a frame as large as the larger one and never larger than the room.
        Item {
            id: over

            readonly property real wide: Math.max(1, below.implicitWidth, above.implicitWidth)
            readonly property real high: Math.max(1, below.implicitHeight, above.implicitHeight)
            readonly property real scaled: Math.min(1, parent.width / wide, (parent.height - slider.height - Theme.space12) / high)

            anchors.horizontalCenter: parent.horizontalCenter
            visible: pictures.hasSlider
            width: Math.max(0, wide * scaled)
            height: Math.max(0, high * scaled)

            Image {
                id: below

                asynchronous: true
                cache: false
                source: pictures.hasSlider ? pictures.address(pictures.before) : ""
                width: implicitWidth * over.scaled
                height: implicitHeight * over.scaled
                // What is swiped away is not seen through what is clear in the other.
                visible: pictures.shownWay === DiffPictures.Onion
            }
            Item {
                anchors { left: cut.right; right: parent.right; top: parent.top; bottom: parent.bottom }
                visible: pictures.shownWay === DiffPictures.Swipe
                clip: true

                Image {
                    x: -parent.x
                    asynchronous: true
                    cache: false
                    source: below.source
                    width: below.width
                    height: below.height
                }
            }
            Item {
                id: cut

                objectName: "pictureCut"
                width: pictures.shownWay === DiffPictures.Swipe ? parent.width * slider.value : parent.width
                height: parent.height
                clip: true
                opacity: pictures.shownWay === DiffPictures.Onion ? slider.value : 1

                Image {
                    id: above

                    asynchronous: true
                    cache: false
                    source: pictures.hasSlider ? pictures.address(pictures.after) : ""
                    width: implicitWidth * over.scaled
                    height: implicitHeight * over.scaled
                }
            }
            Rectangle {
                x: cut.width - width / 2
                width: Theme.focusRing
                height: parent.height
                visible: pictures.shownWay === DiffPictures.Swipe
                color: Theme.accent
            }
        }
        T.Slider {
            id: slider

            objectName: "pictureSlider"
            anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom }
            visible: pictures.hasSlider
            width: Math.min(parent.width, Theme.dialogNarrow)
            height: Theme.control
            value: 0.5
            stepSize: 0.05
            focusPolicy: Qt.StrongFocus

            background: Rectangle {
                y: Math.round((parent.height - height) / 2)
                width: parent.width
                height: Theme.progressHeight
                radius: height / 2
                color: Theme.borderStrong

                Rectangle {
                    width: parent.width * slider.visualPosition
                    height: parent.height
                    radius: parent.radius
                    color: Theme.controlOn
                }
            }
            handle: Rectangle {
                x: slider.visualPosition * (slider.width - width)
                y: Math.round((slider.height - height) / 2)
                width: Theme.switchKnob
                height: width
                radius: width / 2
                color: Theme.controlOn

                FocusRing { shown: slider.visualFocus; targetRadius: slider.handle.width / 2 }
            }

            Accessible.role: Accessible.Slider
            Accessible.name: pictures.shownWay === DiffPictures.Swipe ? "How much of the new picture is shown" : "How strong the new picture is"
        }
        Picture {
            objectName: "pictureDifference"
            anchors.centerIn: parent
            visible: pictures.shownWay === DiffPictures.Difference
            source: visible ? "image://changed/" + pictures.before + "/" + pictures.after : ""
            Accessible.role: Accessible.Graphic
            Accessible.name: "What differs: black where both are the same"
        }
    }
}
