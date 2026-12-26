/* Windows Web Services (webservices.dll): Strukturen als XML, Dienst-Proxy mit SOAP 1.1 und 1.2, Fehlerantworten, Abbruch und
   einfache HTTP-Nachrichten. mingw hat keine webservices.h, deshalb stehen die Strukturen hier. Der Server steckt im Test. */
#include <windows.h>
#include <stdio.h>
#include <stddef.h>

typedef struct { ULONG n; BYTE *p; void *dictionary; ULONG id; } XS;
typedef struct { ULONG n; WCHAR *p; } STR;
typedef struct { ULONG id; const void *value; ULONG size; } PROP;
typedef struct { ULONG min, max; } RANGE;
typedef struct {
    int mapping; const XS *name, *ns; int type; const void *desc; ULONG offset, options; void *def; ULONG count_offset;
    const XS *item, *item_ns; RANGE *range;
} FIELD;
typedef struct {
    ULONG size, align; const FIELD *const *fields; ULONG count; const XS *name, *ns; void *parent; void *subs; ULONG sub_count, options;
} STRUCTD;
typedef struct { const XS *name, *ns; int type; const void *desc; } ELEMENT;
typedef struct { const XS *action; const ELEMENT *body; } MESSAGED;
typedef struct { int type; USHORT in, out; } PARAM;
typedef struct {
    ULONG version; const MESSAGED *in, *out; ULONG in_options, out_options; USHORT count; const PARAM *params; void *stub; int style;
} OPERATION;
typedef struct { STR url; void *headers, *extensions, *identity; } ADDRESS;
typedef struct { void(CALLBACK *callback)(HRESULT, int, void *); void *state; } ASYNC;

#define X(v, s) static const XS v = { sizeof s - 1, (BYTE *)s }
#define COUNT(a) (sizeof a / sizeof *a)
enum { T_BOOL = 0, T_INT32 = 3, T_DOUBLE = 10, T_STRING = 16, T_WSZ = 17, T_BYTES = 18, T_STRUCT = 26 };
enum { F_ATTRIBUTE = 1, F_ELEMENT = 2, F_REPEATING = 3 };

#define FUNCTIONS \
    F(WsCreateHeap, (SIZE_T, SIZE_T, void *, ULONG, void **, void *)) F(WsCreateError, (void *, ULONG, void **)) \
    F(WsResetError, (void *)) F(WsGetErrorProperty, (void *, int, void *, ULONG)) F(WsGetErrorString, (void *, ULONG, STR *)) \
    F(WsGetFaultErrorDetail, (void *, const MESSAGED *, int, void *, void *, ULONG)) \
    F(WsCreateWriter, (void *, ULONG, void **, void *)) F(WsSetOutput, (void *, const void *, const void *, void *, ULONG, void *)) \
    F(WsWriteElement, (void *, const ELEMENT *, int, const void *, ULONG, void *)) \
    F(WsGetWriterProperty, (void *, int, void *, ULONG, void *)) F(WsCreateReader, (void *, ULONG, void **, void *)) \
    F(WsSetInput, (void *, const void *, const void *, void *, ULONG, void *)) F(WsReadToStartElement, (void *, const XS *, const XS *, BOOL *, void *)) \
    F(WsReadElement, (void *, const ELEMENT *, int, void *, void *, ULONG, void *)) \
    F(WsCreateServiceProxy, (int, int, void *, PROP *, ULONG, PROP *, ULONG, void **, void *)) \
    F(WsOpenServiceProxy, (void *, const ADDRESS *, void *, void *)) F(WsCloseServiceProxy, (void *, void *, void *)) \
    F(WsAbortServiceProxy, (void *, void *)) \
    F(WsCall, (void *, const OPERATION *, const void **, void *, void *, ULONG, const ASYNC *, void *)) \
    F(WsCreateChannel, (int, int, PROP *, ULONG, void *, void **, void *)) F(WsOpenChannel, (void *, const ADDRESS *, void *, void *)) \
    F(WsCreateMessageForChannel, (void *, void *, ULONG, void **, void *)) F(WsInitializeMessage, (void *, int, void *, void *)) \
    F(WsAddMappedHeader, (void *, const XS *, int, int, const void *, ULONG, void *)) \
    F(WsGetMappedHeader, (void *, const XS *, int, ULONG, int, int, void *, void *, ULONG, void *)) \
    F(WsWriteMessageStart, (void *, void *, void *, void *)) F(WsWriteMessageEnd, (void *, void *, void *, void *)) \
    F(WsReadMessageStart, (void *, void *, void *, void *)) F(WsReadMessageEnd, (void *, void *, void *, void *)) \
    F(WsGetMessageProperty, (void *, int, void *, ULONG, void *)) F(WsReadBytes, (void *, void *, ULONG, ULONG *, void *)) \
    F(WsCloseChannel, (void *, void *, void *))
#define F(name, args) static HRESULT(WINAPI *name) args;
FUNCTIONS
#undef F
static void(WINAPI *WsFreeHeap)(void *), (WINAPI *WsFreeError)(void *), (WINAPI *WsFreeServiceProxy)(void *), (WINAPI *WsFreeWriter)(void *),
    (WINAPI *WsFreeReader)(void *), (WINAPI *WsFreeMessage)(void *), (WINAPI *WsFreeChannel)(void *);

static void *heap, *error;

/* Rückgabewert und Texte des Fehlerobjekts, danach ist es wieder leer */
static HRESULT show(const char *what, HRESULT hr)
{
    ULONG n = 0, i;
    STR s;
    printf("%s: %08lx", what, (unsigned long)hr);
    WsGetErrorProperty(error, 0, &n, sizeof n);
    for (i = 0; i < n; i++)
        if (!WsGetErrorString(error, i, &s)) printf(" [%.*ls]", (int)s.n, s.p);
    printf("\n");
    WsResetError(error);
    return hr;
}

/* Bestellung mit Attribut, Text, Zahl, Liste und fehlendem Teil */
typedef struct { LONG number; WCHAR *name; double price; ULONG count; STR *items; WCHAR *note; ULONG n; BYTE *raw; BOOL paid; } ORDER;
X(ns, "urn:laden"); X(none, ""); X(x_order, "Bestellung"); X(x_number, "nr"); X(x_name, "Name"); X(x_price, "Preis"); X(x_items, "Waren");
X(x_item, "Ware"); X(x_note, "Notiz"); X(x_raw, "Roh"); X(x_paid, "bezahlt");
static const FIELD f_number = { F_ATTRIBUTE, &x_number, &none, T_INT32, NULL, offsetof(ORDER, number) };
static const FIELD f_name = { F_ELEMENT, &x_name, &ns, T_WSZ, NULL, offsetof(ORDER, name) };
static const FIELD f_price = { F_ELEMENT, &x_price, &ns, T_DOUBLE, NULL, offsetof(ORDER, price) };
static const FIELD f_items = { F_REPEATING, &x_items, &ns, T_STRING, NULL, offsetof(ORDER, items), 0, NULL, offsetof(ORDER, count), &x_item, &ns };
static const FIELD f_note = { F_ELEMENT, &x_note, &ns, T_WSZ, NULL, offsetof(ORDER, note), 2 /* OPTIONAL */ };
static const FIELD f_raw = { F_ELEMENT, &x_raw, &ns, T_BYTES, NULL, offsetof(ORDER, n) };
static const FIELD f_paid = { F_ELEMENT, &x_paid, &ns, T_BOOL, NULL, offsetof(ORDER, paid) };
static const FIELD *const order_fields[] = { &f_number, &f_name, &f_price, &f_items, &f_note, &f_raw, &f_paid };
static const STRUCTD d_order = { sizeof(ORDER), __alignof__(ORDER), order_fields, COUNT(order_fields) };
static const ELEMENT e_order = { &x_order, &ns, T_STRUCT, &d_order };

static void xml(void)
{
    STR items[] = { { 5, L"\u00c4pfel" }, { 5, L"<Nu\u00df>" } };
    ORDER o = { 7, L"J\u00fcrgen & Co", 2.5, 2, items, NULL, 4, (BYTE *)"abcd", TRUE }, *r = NULL;
    struct { int type, charset; } encoding = { 1, 1 };
    int to_buffer = 1;
    struct { int type; const void *p; ULONG n; } input = { 1 };
    struct { ULONG n; BYTE *p; } out = { 0 };
    void *w, *rd;
    const char *broken = "<Bestellung xmlns='urn:laden' nr='x'/>";
    show("Schreiber", WsCreateWriter(NULL, 0, &w, error));
    show("Ausgabe", WsSetOutput(w, &encoding, &to_buffer, NULL, 0, error));
    show("schreiben", WsWriteElement(w, &e_order, 1, &o, sizeof o, error));
    show("Bytes", WsGetWriterProperty(w, 9, &out, sizeof out, error));
    printf("%.*s\n", (int)out.n, out.p);
    show("Leser", WsCreateReader(NULL, 0, &rd, error));
    input.p = out.p;
    input.n = out.n;
    show("Eingabe", WsSetInput(rd, &encoding, &input, NULL, 0, error));
    show("Anfang", WsReadToStartElement(rd, &x_order, &ns, NULL, error));
    if (!show("lesen", WsReadElement(rd, &e_order, 2, heap, &r, sizeof r, error)))
        printf("%ld %d %g %lu %d %d Notiz %d Roh %lu %.4s %d\n", r->number, !wcscmp(r->name, o.name), r->price, r->count, r->items[1].n == 5,
               !memcmp(r->items[1].p, items[1].p, 10), !!r->note, r->n, r->raw, r->paid);
    input.p = broken;
    input.n = strlen(broken);
    WsSetInput(rd, &encoding, &input, NULL, 0, error);
    WsReadToStartElement(rd, &x_order, &ns, NULL, error);
    show("falsche Zahl", WsReadElement(rd, &e_order, 2, heap, &r, sizeof r, error));
    WsFreeWriter(w);
    WsFreeReader(rd);
}

/* Dienst "Rechner": Summe(a, b) -> ergebnis, Liste der Summanden; alles von Hand so beschrieben, wie wsutil.exe es tut */
typedef struct { LONG a, b; } ADD;
typedef struct { LONG result; ULONG count; LONG *parts; } ADDED;
X(x_add, "Summe"); X(x_added, "SummeAntwort"); X(x_a, "a"); X(x_b, "b"); X(x_result, "ergebnis"); X(x_parts, "teile"); X(x_part, "teil");
X(act_add, "urn:laden/Summe"); X(act_added, "urn:laden/SummeAntwort"); X(x_detail, "Grund"); X(act_fault, "urn:laden/Fehler");
static const FIELD f_a = { F_ELEMENT, &x_a, &ns, T_INT32, NULL, offsetof(ADD, a) }, f_b = { F_ELEMENT, &x_b, &ns, T_INT32, NULL, offsetof(ADD, b) };
static const FIELD f_result = { F_ELEMENT, &x_result, &ns, T_INT32, NULL, offsetof(ADDED, result) };
static const FIELD f_parts = { F_REPEATING, &x_parts, &ns, T_INT32, NULL, offsetof(ADDED, parts), 0, NULL, offsetof(ADDED, count), &x_part, &ns };
static const FIELD *const add_fields[] = { &f_a, &f_b }, *const added_fields[] = { &f_result, &f_parts };
static const STRUCTD d_add = { sizeof(ADD), 4, add_fields, 2 }, d_added = { sizeof(ADDED), __alignof__(ADDED), added_fields, 2 };
static const ELEMENT e_add = { &x_add, &ns, T_STRUCT, &d_add }, e_added = { &x_added, &ns, T_STRUCT, &d_added };
static const ELEMENT e_detail = { &x_detail, &ns, T_WSZ, NULL };
static const MESSAGED m_add = { &act_add, &e_add }, m_added = { &act_added, &e_added }, m_detail = { NULL, &e_detail };
static const PARAM add_params[] = { { 0, 0, 0xffff }, { 0, 1, 0xffff }, { 0, 0xffff, 0 }, { 2, 0xffff, 1 }, { 1, 0xffff, 1 } };
static const OPERATION op_add = { 1, &m_add, &m_added, 0, 0, 5, add_params, NULL, 0 };

/* So sieht eine Funktion von wsutil.exe aus: Die Liste liegt auf dem Stapel, auch wenn der Aufruf im Hintergrund weiterläuft */
static __attribute__((noinline)) HRESULT add(void *proxy, LONG a, LONG b, LONG *result, ULONG *count, LONG **parts, const ASYNC *async)
{
    const void *args[] = { &a, &b, &result, &count, &parts };
    return WsCall(proxy, &op_add, args, heap, NULL, 0, async, error);
}
static HANDLE done;
static HRESULT done_hr;
static void CALLBACK finished(HRESULT hr, int model, void *state)
{
    done_hr = hr;
    printf("Rueckruf %08lx %d %s\n", (unsigned long)hr, model, (char *)state);
    SetEvent(done);
}
static void *open_proxy(int port, const char *path, ULONG envelope, ULONG addressing)
{
    PROP props[] = { { 5, &envelope, 4 }, { 6, &addressing, 4 } };
    WCHAR url[99];
    ADDRESS to = { { 0, url } };
    void *p = NULL;
    to.url.n = swprintf(url, COUNT(url), L"http://127.0.0.1:%d/%hs", port, path);
    show("Proxy", WsCreateServiceProxy(8, 0, NULL, NULL, 0, props, 2, &p, error));
    show("oeffnen", WsOpenServiceProxy(p, &to, NULL, error));
    return p;
}
static void service(int port)
{
    ASYNC async = { finished, "da" };
    LONG result = 0, *parts = NULL;
    ULONG count = 0;
    WCHAR *detail = NULL;
    HRESULT hr;
    void *p = open_proxy(port, "rechner", 1, 3);
    done = CreateEventW(NULL, FALSE, FALSE, NULL);
    show("SOAP 1.1", add(p, 30, 12, &result, &count, &parts, NULL));
    if (parts) printf("%ld aus %lu: %ld %ld\n", result, count, parts[0], parts[1]);
    result = 0;
    printf("Hintergrund %08lx\n", (unsigned long)add(p, 1, 2, &result, &count, &parts, &async));
    WaitForSingleObject(done, 20000);
    printf("%ld\n", result);
    show("schliessen", WsCloseServiceProxy(p, NULL, error));
    show("zu", add(p, 1, 2, &result, &count, &parts, NULL));
    WsFreeServiceProxy(p);

    p = open_proxy(port, "rechner", 2, 2);
    show("SOAP 1.2", add(p, -5, 6, &result, &count, &parts, NULL));
    printf("%ld\n", result);
    WsFreeServiceProxy(p);

    p = open_proxy(port, "fehler", 1, 3);
    printf("Fehler %08lx\n", (unsigned long)add(p, 1, 2, &result, &count, &parts, NULL));
    printf("Grund %08lx", (unsigned long)WsGetFaultErrorDetail(error, &m_detail, 2, heap, &detail, sizeof detail));
    printf(" %ls\n", detail ? detail : L"-");
    show("Text", 0);
    WsFreeServiceProxy(p);
    p = open_proxy(port, "verboten", 1, 3);
    show("verboten", add(p, 1, 2, &result, &count, &parts, NULL));
    WsFreeServiceProxy(p);
    p = open_proxy(port, "haengt", 1, 3);
    async.state = "Abbruch";
    printf("haengt %08lx\n", (unsigned long)add(p, 1, 2, &result, &count, &parts, &async));
    Sleep(300);
    hr = WsAbortServiceProxy(p, NULL); /* das Fehlerobjekt gehoert noch dem Aufruf */
    WaitForSingleObject(done, 20000);
    printf("abbrechen %08lx\n", (unsigned long)hr);
    show("abgebrochen", done_hr);
    WsFreeServiceProxy(p);
}

/* HTTP ohne SOAP: Verb, eigene Kopfzeile und Status über die Zuordnung der Nachricht */
static void raw(int port)
{
    static XS x_extra = { 7, (BYTE *)"X-Extra" }, x_type = { 12, (BYTE *)"Content-Type" }, x_verb = { 4, (BYTE *)"Verb" }, x_status = { 10, (BYTE *)"StatusCode" };
    struct { XS name; ULONG options; } extra = { { 7, (BYTE *)"X-Extra" } }, type = { { 12, (BYTE *)"Content-Type" } };
    void *req[] = { &extra }, *res[] = { &type };
    struct { ULONG request, response; void **req; ULONG nreq; void **res; ULONG nres; } mapping = { 2, 1, req, 1, res, 1 };
    ULONG encoding = 8, got = 0, state = 0, status = 0;
    PROP props[] = { { 4, &encoding, 4 }, { 42, &mapping, sizeof mapping } };
    WCHAR url[99], *kind = NULL, *verb = L"GET", *one = L"eins";
    ADDRESS to = { { 0, url } };
    char body[99] = "";
    void *channel, *q, *a, *reader = NULL;
    to.url.n = swprintf(url, COUNT(url), L"http://127.0.0.1:%d/roh", port);
    show("Kanal", WsCreateChannel(8, 0, props, 2, NULL, &channel, error));
    show("auf", WsOpenChannel(channel, &to, NULL, error));
    WsCreateMessageForChannel(channel, NULL, 0, &q, error);
    WsCreateMessageForChannel(channel, NULL, 0, &a, error);
    show("leer", WsInitializeMessage(q, 0, NULL, error));
    WsAddMappedHeader(q, &x_verb, T_WSZ, 2, &verb, sizeof verb, error);
    show("Kopf", WsAddMappedHeader(q, &x_extra, T_WSZ, 2, &one, sizeof one, error));
    show("Start", WsWriteMessageStart(channel, q, NULL, error));
    show("Ende", WsWriteMessageEnd(channel, q, NULL, error));
    show("Antwort", WsReadMessageStart(channel, a, NULL, error));
    show("Status", WsGetMappedHeader(a, &x_status, 1, 0, 7, 1, heap, &status, 4, error));
    WsGetMappedHeader(a, &x_type, 1, 0, T_WSZ, 2, heap, &kind, sizeof kind, error);
    WsGetMessageProperty(a, 6, &reader, sizeof reader, error);
    show("Bytes", WsReadBytes(reader, body, sizeof body - 1, &got, error));
    printf("%lu %ls [%.*s]\n", status, kind ? kind : L"-", (int)got, body);
    show("fertig", WsReadMessageEnd(channel, a, NULL, error));
    WsGetMessageProperty(a, 0, &state, 4, error);
    printf("Zustand %lu\n", state);
    WsFreeMessage(q);
    WsFreeMessage(a);
    WsCloseChannel(channel, NULL, error);
    WsFreeChannel(channel);
}

int main(int argc, char **argv)
{
    HMODULE m = LoadLibraryA("webservices.dll");
    int port = argc > 1 ? atoi(argv[1]) : 0;
#define F(name, args) if (!(name = (void *)GetProcAddress(m, #name))) printf("fehlt: %s\n", #name);
    FUNCTIONS
#undef F
#define G(name) name = (void *)GetProcAddress(m, #name)
    G(WsFreeHeap); G(WsFreeError); G(WsFreeServiceProxy); G(WsFreeWriter); G(WsFreeReader); G(WsFreeMessage); G(WsFreeChannel);
    setvbuf(stdout, NULL, _IONBF, 0);
    WsCreateError(NULL, 0, &error);
    WsCreateHeap(1 << 20, 0, NULL, 0, &heap, error);
    xml();
    service(port);
    raw(port);
    WsFreeHeap(heap);
    WsFreeError(error);
    printf("Schluss\n");
    return 0;
}
