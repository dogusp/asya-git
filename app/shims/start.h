// Making Qt's application and its engine: what has to be closed before either of them looks at the outside.
#pragma once

#include <memory>

#include <QtCore/QByteArray>
#include <QtCore/QString>
#include <QtGui/QGuiApplication>
#include <QtQml/QQmlApplicationEngine>

namespace asyaforgit {

// The environment of this program as Qt reads it. Only at the start, while there is one thread.
void setVariable(const QByteArray& name, const QByteArray& value);
void dropVariable(const QByteArray& name);

// The application, told its own name and nothing of the command line: Qt has options there that load libraries.
std::unique_ptr<QGuiApplication> newApplication(const QByteArray& program);

// The engine loads our own resources, the pictures of our provider and Qt's own QML, and reaches no network.
void secureEngine(QQmlApplicationEngine& engine);

// "wayland", "xcb", "windows", "cocoa", "offscreen".
QString platformName();

// A Mac hands over folders and addresses as events, not as arguments. They go to `addressArrived` in Rust.
void hearAddresses();

// The system asks whether its session may end: `sessionEnds` in Rust, which returns when all is written.
void hearTheSessionEnd();

} // namespace asyaforgit
