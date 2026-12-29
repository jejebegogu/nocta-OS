// PDF lesen: Poppler am Laptop, Qt PDF unter Android. Ein Dokument nur in einem Faden zugleich benutzen.
#pragma once
#include <QImage>
#include <QPainter>
#include <QString>
#include <memory>
#ifdef Q_OS_ANDROID
#include <QPdfDocument>
#include <QPdfDocumentRenderOptions>
#else
#include <poppler-qt6.h>
#endif

class PdfFile {
public:
    explicit PdfFile(const QString &file) {
#ifdef Q_OS_ANDROID
        m_doc = std::make_unique<QPdfDocument>();
        if (m_doc->load(file) != QPdfDocument::Error::None) m_doc.reset();
#else
        m_doc = Poppler::Document::load(file);
        if (m_doc && m_doc->isLocked()) m_doc.reset();
        if (!m_doc) return;
        m_doc->setRenderHint(Poppler::Document::Antialiasing);
        m_doc->setRenderHint(Poppler::Document::TextAntialiasing);
        m_doc->setRenderHint(Poppler::Document::TextSlightHinting, false);
#endif
    }
    int pages() const {
#ifdef Q_OS_ANDROID
        return m_doc ? m_doc->pageCount() : 0;
#else
        return m_doc ? m_doc->numPages() : 0;
#endif
    }
    bool has(int page) const { return page >= 0 && page < pages(); }
    // in Punkt (1/72 Zoll)
    QSizeF size(int page) const {
        if (!has(page)) return {};
#ifdef Q_OS_ANDROID
        return m_doc->pagePointSize(page);
#else
        const auto p = m_doc->page(page);
        return p ? p->pageSizeF() : QSizeF();
#endif
    }
    // Ausschnitt `part` der Seite, wenn sie `full` Pixel groß wäre
    QImage render(int page, QSizeF full, const QRect &part) const {
        if (!has(page) || part.isEmpty()) return {};
#ifdef Q_OS_ANDROID
        QPdfDocumentRenderOptions o;
        o.setScaledSize(full.toSize());
        o.setScaledClipRect(part);
        const QImage img = m_doc->render(page, part.size(), o);
        if (img.isNull()) return {};
        QImage out(img.size(), QImage::Format_RGB32); // PDF ohne eigenen Grund ist sonst durchsichtig
        out.fill(Qt::white);
        QPainter(&out).drawImage(0, 0, img);
        return out;
#else
        const auto p = m_doc->page(page);
        if (!p) return {};
        const QSizeF pt = p->pageSizeF();
        return p->renderToImage(full.width() / pt.width() * 72, full.height() / pt.height() * 72, part.x(), part.y(), part.width(), part.height());
#endif
    }

private:
#ifdef Q_OS_ANDROID
    std::unique_ptr<QPdfDocument> m_doc;
#else
    std::unique_ptr<Poppler::Document> m_doc;
#endif
};
