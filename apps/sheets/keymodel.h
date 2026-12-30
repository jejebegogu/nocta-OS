// Liste von Kennungen für Repeater: Ändert sich die Liste, bleiben die übrigen Zeilen bestehen (samt Eingabe und Fokus),
// statt dass alle neu gebaut werden wie bei einem einfachen Feld als Modell.
#pragma once
#include <QAbstractListModel>
#include <QStringList>

class KeyModel : public QAbstractListModel {
    Q_OBJECT
    Q_PROPERTY(QStringList keys READ keys WRITE setKeys NOTIFY changed)
public:
    using QAbstractListModel::QAbstractListModel;
    QStringList keys() const { return m_keys; }
    void setKeys(const QStringList &next) {
        if (next == m_keys) return;
        for (int i = m_keys.size() - 1; i >= 0; --i)
            if (!next.contains(m_keys[i])) { beginRemoveRows({}, i, i); m_keys.removeAt(i); endRemoveRows(); }
        for (int i = 0; i < next.size(); ++i) {
            const int was = m_keys.indexOf(next[i], i);
            if (was == i) continue;
            if (was > i) { beginMoveRows({}, was, was, {}, i); m_keys.move(was, i); endMoveRows(); }
            else { beginInsertRows({}, i, i); m_keys.insert(i, next[i]); endInsertRows(); }
        }
        emit changed();
    }
    int rowCount(const QModelIndex &parent = {}) const override { return parent.isValid() ? 0 : m_keys.size(); }
    QVariant data(const QModelIndex &i, int) const override { return m_keys.value(i.row()); }
    QHash<int, QByteArray> roleNames() const override { return {{Qt::UserRole, "key"}}; }
signals:
    void changed();

private:
    QStringList m_keys;
};
