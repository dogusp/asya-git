#include "asya-for-git/shims/start.h"

#include <cxx-qt-lib/core/qvector/qvector_QByteArray.h>
#include <cxx-qt-lib/qguiapplication.h>

#include <QtCore/QDir>
#include <QtCore/QEvent>
#include <QtCore/QFileInfo>
#include <QtCore/QLibraryInfo>
#include <QtCore/QUrl>
#include <QtGui/QFileOpenEvent>
#include <QtGui/QSessionManager>
#include <QtNetwork/QNetworkAccessManager>
#include <QtNetwork/QNetworkReply>
#include <QtNetwork/QNetworkRequest>
#include <QtQml/QQmlAbstractUrlInterceptor>
#include <QtQml/QQmlNetworkAccessManagerFactory>

#include "asya-for-git/src/bridge/start.cxxqt.h"

// The compiler reads the sources as UTF-8 (`/utf-8` in app/build.rs for MSVC), or the texts in what Qt makes of our QML would be others.
static_assert(u"−"[0] == 0x2212 && u"−"[1] == 0);

namespace asyaforgit {

namespace {

// A scheme nobody handles, so loading it fails at once.
QUrl refused()
{
    return QUrl(QStringLiteral("refused:"));
}

class ClosedNetwork final : public QNetworkAccessManager {
public:
    using QNetworkAccessManager::QNetworkAccessManager;

protected:
    QNetworkReply* createRequest(Operation operation, const QNetworkRequest& request, QIODevice* data) override
    {
        if (request.url().scheme() == QLatin1String("qrc"))
            return QNetworkAccessManager::createRequest(operation, request, data);
        QNetworkRequest nowhere(request);
        nowhere.setUrl(refused());
        return QNetworkAccessManager::createRequest(operation, nowhere, nullptr);
    }
};

class ClosedNetworkFactory final : public QQmlNetworkAccessManagerFactory {
public:
    QNetworkAccessManager* create(QObject* parent) override { return new ClosedNetwork(parent); }
};

// Every address the engine meets comes by here before anything is read: imports, components, and what `Image.source` was given.
class Gate final : public QQmlAbstractUrlInterceptor {
public:
    QUrl intercept(const QUrl& url, DataType type) override
    {
        const QString scheme = url.scheme();
        if (scheme == QLatin1String("qrc") || scheme == QLatin1String("image"))
            return url;
        return url.isLocalFile() && isOfQt(QDir::cleanPath(url.toLocalFile()), type) ? url : refused();
    }

private:
    static bool isOfQt(const QString& path, DataType type)
    {
        if (!path.startsWith(QDir::cleanPath(QLibraryInfo::path(QLibraryInfo::QmlImportsPath)) + QLatin1Char('/')))
            return false;
        const QString name = QFileInfo(path).fileName();
        switch (type) {
        case QmldirFile:
            return name == QLatin1String("qmldir");
        case QmlFile:
            return name.endsWith(QLatin1String(".qml"));
        case JavaScriptFile:
            return name.endsWith(QLatin1String(".js")) || name.endsWith(QLatin1String(".mjs"));
        case UrlString:
            return false;
        }
        return false;
    }
};

class Listener final : public QObject {
public:
    explicit Listener(QObject* application)
        : QObject(application)
    {
        application->installEventFilter(this);
    }

    bool eventFilter(QObject* watched, QEvent* event) override
    {
        if (event->type() != QEvent::FileOpen || watched != parent())
            return QObject::eventFilter(watched, event);
        addressArrived(QString::fromLatin1(static_cast<QFileOpenEvent*>(event)->url().toEncoded()));
        return true;
    }
};

} // namespace

void setVariable(const QByteArray& name, const QByteArray& value)
{
    qputenv(name.constData(), value);
}

void dropVariable(const QByteArray& name)
{
    qunsetenv(name.constData());
}

std::unique_ptr<QGuiApplication> newApplication(const QByteArray& program)
{
    QVector<QByteArray> words{program};
#ifdef Q_OS_LINUX
    // Qt's own theme for no desktop in particular. A desktop's would bring its libraries, fonts and dialogs into the program; dark or
    // light and the rest come from the portal, through crates/system.
    words << QByteArrayLiteral("-platformtheme") << QByteArrayLiteral("generic");
#endif
    return rust::cxxqtlib1::qguiapplicationNew(words);
}

void secureEngine(QQmlApplicationEngine& engine)
{
    // The engine owns neither.
    static ClosedNetworkFactory network;
    static Gate gate;
    engine.setNetworkAccessManagerFactory(&network);
    engine.addUrlInterceptor(&gate);
    // Plugins lie beside the qmldir of their module, so this closes their way too.
    engine.setImportPathList({QStringLiteral("qrc:/qt/qml"), QLibraryInfo::path(QLibraryInfo::QmlImportsPath)});
}

QString platformName()
{
    return QGuiApplication::platformName();
}

void hearAddresses()
{
    new Listener(QCoreApplication::instance());
}

void hearTheSessionEnd()
{
#ifndef QT_NO_SESSIONMANAGER
    // Directly: on Windows the program may be ended once this has returned.
    QObject::connect(qGuiApp, &QGuiApplication::commitDataRequest, qGuiApp, [](QSessionManager&) { sessionEnds(); }, Qt::DirectConnection);
#endif
}

} // namespace asyaforgit
