// Polkit-Authentifizierungsagent der Nocta-Sitzung (KI-IMG-004): nimmt Anfragen von polkitd
// entgegen (z. B. pkexec von nocta-sysconf, PackageKit-Installationen) und fragt im eigenen
// Dialog nach dem Passwort. Geprüft wird nicht hier, sondern vom setuid-Helfer
// polkit-agent-helper-1 über PAM (PolkitAgentSession).
#pragma once
#include <QMap>
#include <QObject>
#include <QString>
#include <deque>

typedef struct _GTask GTask;
typedef struct _GCancellable GCancellable;
typedef struct _GList GList;
typedef struct _PolkitIdentity PolkitIdentity;
typedef struct _PolkitAgentSession PolkitAgentSession;

class Agent : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool active READ active NOTIFY changed)
    Q_PROPERTY(bool busy READ busy NOTIFY changed)
    Q_PROPERTY(QString message READ message NOTIFY changed)
    Q_PROPERTY(QString actionId READ actionId NOTIFY changed)
    Q_PROPERTY(bool plain READ plain NOTIFY changed) // Anlass ist unser eigener, verständlicher Text
    Q_PROPERTY(QString user READ user NOTIFY changed)
    Q_PROPERTY(QString prompt READ prompt NOTIFY changed)
    Q_PROPERTY(QString error READ error NOTIFY changed)
public:
    explicit Agent(QObject *parent = nullptr);
    ~Agent() override;
    // Bei polkitd anmelden: für die eigene Sitzung (Normalfall) oder – für Tests ohne logind –
    // für einen einzelnen Prozess (wie `pkttyagent --process`).
    bool registerAgent(long pid, QString *err);

    bool active() const { return m_cur != nullptr; }
    bool busy() const { return m_session != nullptr; }
    QString message() const;
    QString actionId() const;
    bool plain() const;
    QString user() const;
    QString prompt() const { return m_prompt; }
    QString error() const { return m_error; }

    Q_INVOKABLE void authenticate(const QString &password);
    Q_INVOKABLE void cancel();

    // Von der GObject-Seite (agent.cpp) aufgerufen
    void begin(GTask *task, const char *actionId, const char *message, const QMap<QString, QString> &details, const char *cookie, GList *identities,
               GCancellable *cancellable);
    void sessionRequest(const char *prompt, bool echo);
    void sessionError(const char *text);
    void sessionCompleted(bool gained);
    void cancelledByPolkit(GTask *task);

signals:
    void changed();
    void asked(); // neue Anfrage: Fenster nach vorn

private:
    struct Request {
        GTask *task = nullptr;
        QString actionId, message, cookie, user;
        bool plain = false;
        PolkitIdentity *identity = nullptr;
        GCancellable *cancellable = nullptr;
        unsigned long cancelHandler = 0;
    };
    void finish(bool ok, const char *why);
    void next();
    void dropSession();

    void *m_listener = nullptr;
    void *m_handle = nullptr;
    std::deque<Request *> m_queue;
    Request *m_cur = nullptr;
    PolkitAgentSession *m_session = nullptr;
    QString m_password, m_prompt, m_error;
};
