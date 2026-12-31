#include "asya-for-git/shims/pictures.h"

#include <algorithm>

#include <QtCore/QBuffer>
#include <QtGui/QImageReader>
#include <QtGui/QPainter>
#include <QtGui/QPainterPath>
#include <QtQuick/QQuickImageProvider>

#include "asya-for-git/src/bridge/pictures.cxxqt.h"

namespace asyaforgit {

namespace {

// The bytes come from a server. A small file can hold a picture that fills the memory.
constexpr int LARGEST_SIDE = 2048;
constexpr int LARGEST_SHOWN = 512;

// `requestImage` is called on a thread of Qt's own, as QML asks for it asynchronously.
class Pictures final : public QQuickImageProvider {
public:
    Pictures()
        : QQuickImageProvider(QQuickImageProvider::Image)
    {
    }

    QImage requestImage(const QString& id, QSize* size, const QSize& requested) override
    {
        const QImage whole = decoded(pictureBytes(id));
        if (whole.isNull())
            return {};
        const int wanted = std::max(requested.width(), requested.height());
        const int side = std::clamp(wanted > 0 ? wanted : std::min(whole.width(), whole.height()), 1, LARGEST_SHOWN);
        const QImage filled = whole.scaled(side, side, Qt::KeepAspectRatioByExpanding, Qt::SmoothTransformation);

        QImage round(side, side, QImage::Format_ARGB32_Premultiplied);
        round.fill(Qt::transparent);
        QPainter painter(&round);
        painter.setRenderHint(QPainter::Antialiasing);
        QPainterPath circle;
        circle.addEllipse(0, 0, side, side);
        painter.setClipPath(circle);
        painter.drawImage((side - filled.width()) / 2, (side - filled.height()) / 2, filled);
        painter.end();
        if (size != nullptr)
            *size = round.size();
        return round;
    }

private:
    static QImage decoded(QByteArray bytes)
    {
        QBuffer buffer(&bytes);
        buffer.open(QIODevice::ReadOnly);
        // By what the bytes are, not by what the server said. SVG is not among them: it is a document.
        const QByteArray format = QImageReader::imageFormat(&buffer);
        if (format != "png" && format != "jpeg" && format != "gif" && format != "webp")
            return {};
        QImageReader reader(&buffer, format);
        reader.setAutoTransform(true);
        const QSize size = reader.size();
        if (!size.isValid() || size.width() > LARGEST_SIDE || size.height() > LARGEST_SIDE)
            return {};
        return reader.read();
    }
};

} // namespace

void addPictures(QQmlApplicationEngine& engine)
{
    engine.addImageProvider(QStringLiteral("avatar"), new Pictures);
}

} // namespace asyaforgit
