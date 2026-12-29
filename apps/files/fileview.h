// Sortieren und Filtern (D-201), Kacheln oder Liste (D-225): liegt zwischen FolderListModel und Raster, in Dateien und in der
// Dateiauswahl. Ab Werk steht oben, was zuletzt in den Ordner kam. Die Sortierung merkt sich jeder Ordner in ~/.config/nocta/files-sort, Filter nie:
// Ein vergessener Filter sähe aus wie verschwundene Dateien.
#pragma once
#include <QCollator>
#include <QDate>
#include <QHash>
#include <QSortFilterProxyModel>
#include <QVariantList>

class FileView : public QSortFilterProxyModel {
    Q_OBJECT
    Q_PROPERTY(QAbstractItemModel *files READ sourceModel WRITE setFiles NOTIFY filesChanged)
    Q_PROPERTY(QString dir READ dir WRITE setDir NOTIFY dirChanged)        // lädt die gemerkte Sortierung
    Q_PROPERTY(QString sortKey READ sortKey NOTIFY sortChanged)            // added, modified, opened, name, size, type
    Q_PROPERTY(bool descending READ descending NOTIFY sortChanged)
    Q_PROPERTY(bool byDate READ byDate NOTIFY sortChanged)
    Q_PROPERTY(bool foldersFirst READ foldersFirst WRITE setFoldersFirst NOTIFY sortChanged) // nach Datum; sonst stehen Ordner immer vorn
    Q_PROPERTY(bool list READ list WRITE setList NOTIFY listChanged)        // Liste statt Kacheln, für alle Ordner
    Q_PROPERTY(QString dateKey READ dateKey NOTIFY sortChanged)            // welches Datum die Liste zeigt
    Q_PROPERTY(QString text READ text WRITE setText NOTIFY filterChanged)  // Name enthält; mit * und ? als Muster
    Q_PROPERTY(QString type READ type WRITE setType NOTIFY filterChanged)  // Gruppe aus types() oder „.endung“
    Q_PROPERTY(QString age READ age WRITE setAge NOTIFY filterChanged)     // aus ages()
    Q_PROPERTY(bool filtered READ filtered NOTIFY filterChanged)
    Q_PROPERTY(int count READ count NOTIFY countChanged)
    Q_PROPERTY(int total READ total NOTIFY countChanged)
public:
    explicit FileView(QObject *parent = nullptr);
    void setFiles(QAbstractItemModel *m);
    QString dir() const { return m_dir; }
    void setDir(const QString &d);
    QString sortKey() const { return m_key; }
    bool descending() const { return m_desc; }
    bool byDate() const { return m_key == "added" || m_key == "modified" || m_key == "opened"; }
    bool list() const { return m_list; }
    void setList(bool on);
    QString dateKey() const { return byDate() ? m_key : QString("modified"); }
    bool foldersFirst() const { return m_foldersFirst; }
    void setFoldersFirst(bool on); // gilt für alle Ordner
    QString text() const { return m_text; }
    void setText(const QString &t);
    QString type() const { return m_type; }
    void setType(const QString &t);
    QString age() const { return m_age; }
    void setAge(const QString &a);
    bool filtered() const { return !m_text.isEmpty() || !m_type.isEmpty() || !m_age.isEmpty(); }
    int count() const { return rowCount(); }
    int total() const { return sourceModel() ? sourceModel()->rowCount() : 0; }

    Q_INVOKABLE QVariant get(int row, const QString &role) const;
    // Sortieren und für den Ordner merken. Derselbe Schlüssel noch einmal dreht die Richtung um;
    // Datum und Größe beginnen mit dem Neuesten bzw. Größten.
    Q_INVOKABLE void sortBy(const QString &key);
    Q_INVOKABLE void rereadOpened(); // andere Fenster und Programme öffnen auch
    Q_INVOKABLE void clearFilter();
    Q_INVOKABLE static QVariantList sorts();            // {id, label}
    Q_INVOKABLE static QString label(const QString &key);
    Q_INVOKABLE QString dateText(const QString &path, const QDateTime &changed) const;
    static QString shortDate(qint64 ms, const QDate &today);
    Q_INVOKABLE static QVariantList types();
    Q_INVOKABLE static QVariantList ages();
    Q_INVOKABLE QVariantList endings() const;           // im Ordner vorhandene Endungen, häufigste zuerst
    Q_INVOKABLE static QString direction(const QString &key, bool descending); // „Neueste zuerst“
    Q_INVOKABLE QString typeLabel() const;
    Q_INVOKABLE QString ageLabel() const;
    static bool ageFits(const QString &age, const QDate &day, const QDate &today);
    static QString group(const QString &path);
    // Seit wann die Datei so hier liegt: Kopieren, Herunterladen, Verschieben, Umbenennen und
    // Schreiben setzen diese Zeit, auch wenn „geändert“ das alte Datum behält. ms seit 1970, 0 = unbekannt
    static qint64 arrived(const QString &path);
signals:
    void filesChanged();
    void dirChanged();
    void sortChanged();
    void listChanged();
    void datesChanged(); // etwas wurde geöffnet
    void filterChanged();
    void countChanged();

protected:
    bool filterAcceptsRow(int row, const QModelIndex &parent) const override;
    bool lessThan(const QModelIndex &a, const QModelIndex &b) const override;

private:
    QVariant source(int row, const char *role) const;
    void readRoles();
    void refilter();
    qint64 openedAt(const QString &path) const;
    void forget(int first, int last);
    qint64 arrivedAt(const QString &path, const QDateTime &changed) const;
    QString m_dir, m_key = "added", m_text, m_type, m_age;
    bool m_desc = true, m_foldersFirst = false, m_list = false;
    mutable bool m_openedRead = false;
    mutable QHash<QString, qint64> m_opened;
    QCollator m_order;
    QHash<QByteArray, int> m_roles;
    mutable QHash<QString, qint64> m_arrived;
    mutable QHash<QString, QString> m_groups; // Pfad und Änderungszeit → Gruppe, fürs Blättern im Filter
};
