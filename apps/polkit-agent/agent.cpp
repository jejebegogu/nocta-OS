// glib vor Qt einbinden: Qt definiert `signals` als Makro, glib nutzt es als Feldnamen
#define POLKIT_AGENT_I_KNOW_API_IS_SUBJECT_TO_CHANGE
#include <polkitagent/polkitagent.h>
#include "agent.h"
#include <QProcess>
#include <pwd.h>
#include <unistd.h>
#include "i18n.h"
#include "reason.h"

// ---- GObject-Seite: PolkitAgentListener-Unterklasse, leitet an Agent weiter ----

static Agent *g_agent = nullptr;

typedef struct {
    PolkitAgentListener parent;
} NoctaListener;
typedef struct {
    PolkitAgentListenerClass parent_class;
} NoctaListenerClass;

G_DEFINE_TYPE(NoctaListener, nocta_listener, POLKIT_AGENT_TYPE_LISTENER)

static void nocta_initiate(PolkitAgentListener *listener, const gchar *action_id, const gchar *message,
                           const gchar * /*icon_name*/, PolkitDetails *details, const gchar *cookie,
                           GList *identities, GCancellable *cancellable, GAsyncReadyCallback callback,
                           gpointer user_data) {
    GTask *task = g_task_new(listener, cancellable, callback, user_data);
    QMap<QString, QString> info;
    if (gchar **keys = details ? polkit_details_get_keys(details) : nullptr) {
        for (gchar **k = keys; *k; ++k) info[QString::fromUtf8(*k)] = QString::fromUtf8(polkit_details_lookup(details, *k));
        g_strfreev(keys);
    }
    g_agent->begin(task, action_id, message, info, cookie, identities, cancellable);
}

static gboolean nocta_finish(PolkitAgentListener *, GAsyncResult *res, GError **error) {
    return g_task_propagate_boolean(G_TASK(res), error);
}

static void nocta_listener_init(NoctaListener *) {}
static void nocta_listener_class_init(NoctaListenerClass *klass) {
    auto *l = POLKIT_AGENT_LISTENER_CLASS(klass);
    l->initiate_authentication = nocta_initiate;
    l->initiate_authentication_finish = nocta_finish;
}

// ---- Agent ----

Agent::Agent(QObject *parent) : QObject(parent) {
    g_agent = this;
    m_listener = g_object_new(nocta_listener_get_type(), nullptr);
}

Agent::~Agent() {
    if (m_handle) polkit_agent_listener_unregister(m_handle);
    if (m_listener) g_object_unref(m_listener);
    g_agent = nullptr;
}

bool Agent::registerAgent(long pid, QString *err) {
    GError *e = nullptr;
    PolkitSubject *subject = pid > 0 ? polkit_unix_process_new_for_owner(pid, 0, -1)
                                     : polkit_unix_session_new_for_process_sync(getpid(), nullptr, &e);
    if (!subject) {
        if (err) *err = QStringLiteral("Keine Sitzung gefunden: %1").arg(e ? e->message : "?");
        if (e) g_error_free(e);
        return false;
    }
    m_handle = polkit_agent_listener_register(POLKIT_AGENT_LISTENER(m_listener), POLKIT_AGENT_REGISTER_FLAGS_NONE,
                                              subject, "/org/nocta/PolicyKit1/AuthenticationAgent", nullptr, &e);
    g_object_unref(subject);
    if (!m_handle) {
        if (err) *err = QString::fromUtf8(e ? e->message : "unbekannter Fehler");
        if (e) g_error_free(e);
        return false;
    }
    return true;
}

QString Agent::message() const { return m_cur ? m_cur->message : QString(); }
QString Agent::actionId() const { return m_cur ? m_cur->actionId : QString(); }
bool Agent::plain() const { return m_cur && m_cur->plain; }
QString Agent::user() const { return m_cur ? m_cur->user : QString(); }

static void on_cancelled(GCancellable *, gpointer task) {
    if (g_agent) g_agent->cancelledByPolkit(static_cast<GTask *>(task));
}

void Agent::begin(GTask *task, const char *actionId, const char *message, const QMap<QString, QString> &details, const char *cookie, GList *identities,
                  GCancellable *cancellable) {
    auto *r = new Request;
    r->task = task;
    r->actionId = QString::fromUtf8(actionId);
    r->message = nocta::reason(r->actionId, details);
    r->plain = !r->message.isEmpty();
    if (!r->plain) r->message = QString::fromUtf8(message);
    r->cookie = QString::fromUtf8(cookie);
    // Identität wählen: der eigene Benutzer, wenn er in der Liste steht (auth_self / Admin),
    // sonst das erste Benutzerkonto (meist ein Administrator bzw. root).
    PolkitIdentity *pick = nullptr;
    for (GList *l = identities; l; l = l->next) {
        auto *id = POLKIT_IDENTITY(l->data);
        if (!POLKIT_IS_UNIX_USER(id)) continue;
        if (!pick) pick = id;
        if (polkit_unix_user_get_uid(POLKIT_UNIX_USER(id)) == (gint)getuid()) {
            pick = id;
            break;
        }
    }
    if (pick) {
        r->identity = POLKIT_IDENTITY(g_object_ref(pick));
        const uid_t uid = polkit_unix_user_get_uid(POLKIT_UNIX_USER(pick));
        if (const passwd *pw = getpwuid(uid)) {
            QString real = QString::fromUtf8(pw->pw_gecos).section(',', 0, 0);
            r->user = real.isEmpty() ? QString::fromUtf8(pw->pw_name) : real + " (" + QString::fromUtf8(pw->pw_name) + ")";
        } else {
            r->user = QString::number(uid);
        }
    }
    if (cancellable) {
        r->cancellable = G_CANCELLABLE(g_object_ref(cancellable));
        r->cancelHandler = g_cancellable_connect(cancellable, G_CALLBACK(on_cancelled), task, nullptr);
    }
    if (!r->identity) {
        g_task_return_new_error(task, POLKIT_ERROR, POLKIT_ERROR_FAILED, "Kein Benutzerkonto zur Anmeldung angeboten");
        g_object_unref(task);
        delete r;
        return;
    }
    m_queue.push_back(r);
    if (!m_cur) next();
}

void Agent::next() {
    m_error.clear();
    m_prompt.clear();
    m_cur = nullptr;
    if (!m_queue.empty()) {
        m_cur = m_queue.front();
        m_queue.pop_front();
    }
    emit changed();
    if (m_cur) emit asked();
}

static void on_request(PolkitAgentSession *, const gchar *prompt, gboolean echo_on, gpointer) {
    if (g_agent) g_agent->sessionRequest(prompt, echo_on);
}
static void on_show_error(PolkitAgentSession *, const gchar *text, gpointer) {
    if (g_agent) g_agent->sessionError(text);
}
static void on_completed(PolkitAgentSession *, gboolean gained, gpointer) {
    if (g_agent) g_agent->sessionCompleted(gained);
}

void Agent::authenticate(const QString &password) {
    if (!m_cur || m_session) return;
    m_password = password;
    m_error.clear();
    m_session = polkit_agent_session_new(m_cur->identity, m_cur->cookie.toUtf8().constData());
    g_signal_connect(m_session, "request", G_CALLBACK(on_request), nullptr);
    g_signal_connect(m_session, "show-error", G_CALLBACK(on_show_error), nullptr);
    g_signal_connect(m_session, "completed", G_CALLBACK(on_completed), nullptr);
    emit changed();
    polkit_agent_session_initiate(m_session);
}

void Agent::sessionRequest(const char *prompt, bool /*echo*/) {
    m_prompt = QString::fromUtf8(prompt).trimmed();
    if (!m_session) return;
    polkit_agent_session_response(m_session, m_password.toUtf8().constData());
    // Passwort nicht länger als nötig im Speicher halten
    m_password.fill(QChar(0));
    m_password.clear();
}

void Agent::sessionError(const char *text) { m_error = QString::fromUtf8(text); }

void Agent::dropSession() {
    if (!m_session) return;
    g_signal_handlers_disconnect_by_data(m_session, nullptr);
    g_object_unref(m_session);
    m_session = nullptr;
}

void Agent::sessionCompleted(bool gained) {
    dropSession();
    m_password.fill(QChar(0));
    m_password.clear();
    if (gained) {
        finish(true, nullptr);
    } else {
        if (m_error.isEmpty()) m_error = nocta::tr("Falsches Passwort – bitte erneut versuchen.");
        QProcess::startDetached("nocta-ctl", {"sound", "play", "error"});
        emit changed();
    }
}

void Agent::finish(bool ok, const char *why) {
    if (!m_cur) return;
    Request *r = m_cur;
    if (r->cancellable) {
        g_cancellable_disconnect(r->cancellable, r->cancelHandler);
        g_object_unref(r->cancellable);
    }
    if (ok) g_task_return_boolean(r->task, TRUE);
    else g_task_return_new_error(r->task, POLKIT_ERROR, POLKIT_ERROR_CANCELLED, "%s", why);
    g_object_unref(r->task);
    g_object_unref(r->identity);
    delete r;
    next();
}

void Agent::cancel() {
    if (!m_cur) return;
    if (m_session) {
        polkit_agent_session_cancel(m_session);
        dropSession();
    }
    finish(false, "Vom Benutzer abgebrochen");
}

void Agent::cancelledByPolkit(GTask *task) {
    // polkitd hat die Anfrage zurückgezogen (z. B. pkexec beendet)
    if (m_cur && m_cur->task == task) {
        // aus dem Signal heraus nicht sofort freigeben – erst im nächsten Durchlauf
        QMetaObject::invokeMethod(this, [this] { cancel(); }, Qt::QueuedConnection);
        return;
    }
    for (auto it = m_queue.begin(); it != m_queue.end(); ++it) {
        if ((*it)->task != task) continue;
        // Wartende Anfrage: ohne Dialog verwerfen (Handler wird beim Trennen nicht mehr gerufen)
        Request *r = *it;
        m_queue.erase(it);
        QMetaObject::invokeMethod(this, [r] {
            g_cancellable_disconnect(r->cancellable, r->cancelHandler);
            g_object_unref(r->cancellable);
            g_task_return_new_error(r->task, POLKIT_ERROR, POLKIT_ERROR_CANCELLED, "Zurückgezogen");
            g_object_unref(r->task);
            g_object_unref(r->identity);
            delete r;
        }, Qt::QueuedConnection);
        break;
    }
}
