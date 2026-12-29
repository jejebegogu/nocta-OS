// PDF lesen: Poppler am Laptop, unter Android der eingebaute Leser (PdfPages.java).
// Ein Dokument nur in einem Faden zugleich benutzen.
#pragma once
#include <QImage>
#include <QRect>
#include <QString>

#ifdef Q_OS_ANDROID
#include <QJniObject>
class PdfFile {
public:
    explicit PdfFile(const QString &file);
    ~PdfFile();
    PdfFile(const PdfFile &) = delete;
    int pages() const { return m_pages; }
    bool has(int page) const { return page >= 0 && page < m_pages; }
    QSizeF size(int page) const;
    QImage render(int page, QSizeF full, const QRect &part) const;

private:
    QJniObject m_doc;
    int m_pages = 0;
};
#else
#include <memory>
#include <poppler-qt6.h>
class PdfFile {
public:
    explicit PdfFile(const QString &file) : m_doc(Poppler::Document::load(file)) {
        if (m_doc && m_doc->isLocked()) m_doc.reset();
        if (!m_doc) return;
        m_doc->setRenderHint(Poppler::Document::Antialiasing);
        m_doc->setRenderHint(Poppler::Document::TextAntialiasing);
        m_doc->setRenderHint(Poppler::Document::TextSlightHinting, false);
    }
    int pages() const { return m_doc ? m_doc->numPages() : 0; }
    bool has(int page) const { return page >= 0 && page < pages(); }
    // in Punkt (1/72 Zoll)
    QSizeF size(int page) const {
        const auto p = has(page) ? m_doc->page(page) : nullptr;
        return p ? p->pageSizeF() : QSizeF();
    }
    // Ausschnitt `part` der Seite, wenn sie `full` Pixel groß wäre
    QImage render(int page, QSizeF full, const QRect &part) const {
        const auto p = has(page) ? m_doc->page(page) : nullptr;
        if (!p) return {};
        const QSizeF pt = p->pageSizeF();
        return p->renderToImage(full.width() / pt.width() * 72, full.height() / pt.height() * 72, part.x(), part.y(), part.width(), part.height());
    }

private:
    std::unique_ptr<Poppler::Document> m_doc;
};
#endif
