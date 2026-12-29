#include "pdf.h"
#include <QJniEnvironment>
#include <android/bitmap.h>

constexpr const char *kClass = "os/nocta/penumbra/PdfPages";

PdfFile::PdfFile(const QString &file)
    : m_doc(QJniObject::callStaticObjectMethod(kClass, "open", "(Ljava/lang/String;)Los/nocta/penumbra/PdfPages;", QJniObject::fromString(file).object<jstring>())) {
    if (m_doc.isValid()) m_pages = m_doc.callMethod<jint>("count");
}
PdfFile::~PdfFile() {
    if (m_doc.isValid()) m_doc.callMethod<void>("close");
}
QSizeF PdfFile::size(int page) const {
    if (!has(page)) return {};
    return QSizeF(m_doc.callMethod<jint>("width", "(I)I", jint(page)), m_doc.callMethod<jint>("height", "(I)I", jint(page)));
}
QImage PdfFile::render(int page, QSizeF full, const QRect &part) const {
    if (!has(page) || part.isEmpty()) return {};
    const QJniObject b = m_doc.callObjectMethod("render", "(IFFIIII)Landroid/graphics/Bitmap;", jint(page), jfloat(full.width()), jfloat(full.height()),
                                                jint(part.x()), jint(part.y()), jint(part.width()), jint(part.height()));
    if (!b.isValid()) return {};
    QJniEnvironment env;
    AndroidBitmapInfo info;
    void *px = nullptr;
    QImage out;
    if (AndroidBitmap_getInfo(env.jniEnv(), b.object(), &info) == 0 && AndroidBitmap_lockPixels(env.jniEnv(), b.object(), &px) == 0) {
        out = QImage(static_cast<const uchar *>(px), int(info.width), int(info.height), qsizetype(info.stride), QImage::Format_RGBX8888).convertToFormat(QImage::Format_RGB32);
        AndroidBitmap_unlockPixels(env.jniEnv(), b.object());
    }
    b.callMethod<void>("recycle"); // sonst sammelt sich beim Blättern Speicher an
    return out;
}
