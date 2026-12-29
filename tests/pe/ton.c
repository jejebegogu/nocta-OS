/* Ton: WASAPI-Wiedergabe mit Ereignis, Mitschnitt der Ausgabe (Loopback), waveOut und Multimedia-Timer.
   Der Mitschnitt zeigt, ob das Gespielte mit richtiger Tonhöhe und Lautstärke beim Server ankommt. */
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <mmsystem.h>
#include <math.h>
#include <stdio.h>
#include <functiondiscoverykeys_devpkey.h>

#define MUSS(x)                                                    \
    do {                                                           \
        HRESULT h_ = (x);                                          \
        if (h_ != S_OK) {                                          \
            printf("Zeile %d: %#lx\n", __LINE__, (unsigned long)h_); \
            exit(1);                                               \
        }                                                          \
    } while (0)

static IMMDeviceEnumerator *liste;
static IAudioClient *mit;
static IAudioCaptureClient *fang;

static void geraete(void) {
    for (int fluss = 0; fluss < 2; fluss++) {
        IMMDeviceCollection *alle;
        IMMDevice *g, *g2;
        IPropertyStore *p;
        IMMEndpoint *ende;
        PROPVARIANT v;
        UINT n;
        EDataFlow f;
        LPWSTR id;
        DWORD zustand;
        MUSS(IMMDeviceEnumerator_EnumAudioEndpoints(liste, fluss, DEVICE_STATE_ACTIVE, &alle));
        MUSS(IMMDeviceCollection_GetCount(alle, &n));
        MUSS(IMMDeviceCollection_Item(alle, 0, &g));
        MUSS(IMMDevice_OpenPropertyStore(g, STGM_READ, &p));
        PropVariantInit(&v);
        MUSS(IPropertyStore_GetValue(p, &PKEY_Device_FriendlyName, &v));
        MUSS(IMMDevice_QueryInterface(g, &IID_IMMEndpoint, (void **)&ende));
        MUSS(IMMEndpoint_GetDataFlow(ende, &f));
        MUSS(IMMDevice_GetId(g, &id));
        MUSS(IMMDeviceEnumerator_GetDevice(liste, id, &g2));
        MUSS(IMMDevice_GetState(g2, &zustand));
        printf("%u x %ls, Richtung %d, Zustand %lu\n", n, v.pwszVal, f, zustand);
        PropVariantClear(&v);
        CoTaskMemFree(id);
        IMMEndpoint_Release(ende);
        IPropertyStore_Release(p);
        IMMDevice_Release(g2);
        IMMDevice_Release(g);
        IMMDeviceCollection_Release(alle);
    }
}

static IAudioClient *strom(EDataFlow fluss) {
    IMMDevice *g;
    IAudioClient *c;
    MUSS(IMMDeviceEnumerator_GetDefaultAudioEndpoint(liste, fluss, eConsole, &g));
    MUSS(IMMDevice_Activate(g, &IID_IAudioClient, CLSCTX_ALL, NULL, (void **)&c));
    IMMDevice_Release(g);
    return c;
}

/* Alles Mitgeschnittene auswerten und wegwerfen: Tonhöhe aus Nulldurchgängen, Spitze */
static void hoeren(const char *was, double soll, double spitze_soll) {
    static float x[48000 * 4];
    int n = 0;
    UINT32 frames;
    BYTE *d;
    DWORD flags;
    UINT64 lage, zeit;
    while (IAudioCaptureClient_GetBuffer(fang, &d, &frames, &flags, &lage, &zeit) == S_OK) {
        for (UINT32 i = 0; i < frames && n < 48000 * 4; i++) x[n++] = ((float *)d)[2 * i];
        MUSS(IAudioCaptureClient_ReleaseBuffer(fang, frames));
    }
    float spitze = 0;
    for (int i = 0; i < n; i++) spitze = fmaxf(spitze, fabsf(x[i]));
    int erster = -1, letzter = 0, durch = 0, a = 0, b = n - 1;
    /* Ränder weg: nur der Bereich, in dem der Ton klingt */
    while (a < n && fabsf(x[a]) < spitze / 2) a++;
    while (b > a && fabsf(x[b]) < spitze / 2) b--;
    for (int i = a + 1; i <= b; i++)
        if (x[i - 1] < 0 && x[i] >= 0) {
            if (erster < 0) erster = i;
            else durch++;
            letzter = i;
        }
    double hz = letzter > erster ? durch * 48000.0 / (letzter - erster) : 0;
    double dauer = (b - a) / 48000.0;
    int gut = fabs(hz - soll) < soll * 0.02 && fabs(spitze - spitze_soll) < 0.02 && dauer > 0.45 && dauer < 0.6;
    if (gut) printf("%s: gehoert\n", was);
    else printf("%s: %.1f Hz statt %.1f, Spitze %.3f statt %.3f, %.3f s, %d Werte\n", was, hz, soll, spitze, spitze_soll, dauer, n);
}

static void aufnehmen(EDataFlow fluss, DWORD flags) {
    WAVEFORMATEX *mix;
    mit = strom(fluss);
    MUSS(IAudioClient_GetMixFormat(mit, &mix));
    printf("Mischformat %#x, %u Kanaele, %lu Hz, %u Bit\n", mix->wFormatTag, mix->nChannels, mix->nSamplesPerSec, mix->wBitsPerSample);
    MUSS(IAudioClient_IsFormatSupported(mit, AUDCLNT_SHAREMODE_SHARED, mix, NULL));
    MUSS(IAudioClient_Initialize(mit, AUDCLNT_SHAREMODE_SHARED, flags, 20000000, 0, mix, NULL));
    CoTaskMemFree(mix);
    MUSS(IAudioClient_GetService(mit, &IID_IAudioCaptureClient, (void **)&fang));
    MUSS(IAudioClient_Start(mit));
}

static void spielen(float laut) {
    IAudioClient *c = strom(eRender);
    IAudioRenderClient *r;
    IAudioClock *uhr;
    ISimpleAudioVolume *v;
    WAVEFORMATEX f = {WAVE_FORMAT_PCM, 2, 44100, 44100 * 4, 4, 16, 0};
    HANDLE ev = CreateEventW(NULL, FALSE, FALSE, NULL);
    UINT32 puffer, belegt;
    UINT64 takt, stelle, zeit;
    BYTE *d;
    REFERENCE_TIME p1, p2;
    MUSS(IAudioClient_GetDevicePeriod(c, &p1, &p2));
    MUSS(IAudioClient_Initialize(c, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, p1 * 5, 0, &f, NULL));
    printf("zweimal: %#lx, ", (unsigned long)IAudioClient_Initialize(c, 0, 0, 0, 0, &f, NULL));
    printf("ohne Ereignis: %#lx\n", (unsigned long)IAudioClient_Start(c));
    MUSS(IAudioClient_SetEventHandle(c, ev));
    MUSS(IAudioClient_GetBufferSize(c, &puffer));
    MUSS(IAudioClient_GetService(c, &IID_IAudioRenderClient, (void **)&r));
    MUSS(IAudioClient_GetService(c, &IID_IAudioClock, (void **)&uhr));
    MUSS(IAudioClient_GetService(c, &IID_ISimpleAudioVolume, (void **)&v));
    MUSS(ISimpleAudioVolume_SetMasterVolume(v, laut, NULL));
    float l2 = 0;
    MUSS(ISimpleAudioVolume_GetMasterVolume(v, &l2));
    int n = 0, ende = 44100 / 2, an = 0;
    while (n < ende) {
        MUSS(IAudioClient_GetCurrentPadding(c, &belegt));
        UINT32 frei = puffer - belegt;
        if (frei > (UINT32)(ende - n)) frei = ende - n;
        MUSS(IAudioRenderClient_GetBuffer(r, frei, &d));
        for (UINT32 i = 0; i < frei; i++, n++) {
            short s = (short)(8192 * sin(2 * 3.14159265358979 * 440 * n / 44100));
            ((short *)d)[2 * i] = ((short *)d)[2 * i + 1] = s;
        }
        MUSS(IAudioRenderClient_ReleaseBuffer(r, frei, 0));
        if (!an) MUSS(IAudioClient_Start(c));
        an = 1;
        if (n < ende && WaitForSingleObject(ev, 1000) != WAIT_OBJECT_0) printf("kein Ereignis\n");
    }
    Sleep(250);
    MUSS(IAudioClock_GetFrequency(uhr, &takt));
    MUSS(IAudioClock_GetPosition(uhr, &stelle, &zeit));
    MUSS(IAudioClient_Stop(c));
    printf("Puffer %u, Lautstaerke %.2f, gespielt %.1f s\n", puffer, l2, (double)stelle / takt);
    MUSS(IAudioClient_Reset(c));
    MUSS(IAudioClock_GetPosition(uhr, &stelle, NULL));
    printf("nach Reset %d\n", (int)stelle);
    ISimpleAudioVolume_Release(v);
    IAudioClock_Release(uhr);
    IAudioRenderClient_Release(r);
    IAudioClient_Release(c);
    CloseHandle(ev);
}

static volatile LONG fertig, ticks;
static void CALLBACK wave_ruf(HWAVEOUT h, UINT m, DWORD_PTR inst, DWORD_PTR a, DWORD_PTR b) {
    if (m == WOM_DONE && inst == 7) InterlockedIncrement(&fertig);
}
static void CALLBACK takt_ruf(UINT id, UINT m, DWORD_PTR u, DWORD_PTR a, DWORD_PTR b) {
    if (u == 9) InterlockedIncrement(&ticks);
}

static void wave(void) {
    static short s[4][22050 / 8];
    WAVEFORMATEX f = {WAVE_FORMAT_PCM, 1, 22050, 44100, 2, 16, 0};
    WAVEHDR h[4] = {0};
    HWAVEOUT w;
    WAVEOUTCAPSW caps;
    MMTIME t = {TIME_SAMPLES};
    printf("waveOut: %u Geraet, ", waveOutGetNumDevs());
    MUSS(waveOutGetDevCapsW(WAVE_MAPPER, &caps, sizeof caps));
    printf("%u Kanaele\n", caps.wChannels);
    MUSS(waveOutOpen(&w, WAVE_MAPPER, &f, (DWORD_PTR)wave_ruf, 7, CALLBACK_FUNCTION));
    for (int b = 0, n = 0; b < 4; b++) {
        for (int i = 0; i < 22050 / 8; i++, n++) s[b][i] = (short)(16384 * sin(2 * 3.14159265358979 * 880 * n / 22050));
        h[b].lpData = (char *)s[b];
        h[b].dwBufferLength = sizeof s[b];
        MUSS(waveOutPrepareHeader(w, &h[b], sizeof h[b]));
        MUSS(waveOutWrite(w, &h[b], sizeof h[b]));
    }
    printf("schliessen beim Spielen: %u\n", waveOutClose(w));
    for (int i = 0; i < 300 && fertig < 4; i++) Sleep(10);
    MUSS(waveOutGetPosition(w, &t, sizeof t));
    printf("fertig %ld, Stelle %lu, Kennzeichen %#lx\n", fertig, t.u.sample, h[3].dwFlags);
    MUSS(waveOutUnprepareHeader(w, &h[3], sizeof h[3]));
    MUSS(waveOutClose(w));
}

int main(void) {
    MUSS(CoInitializeEx(NULL, COINIT_MULTITHREADED));
    MUSS(CoCreateInstance(&CLSID_MMDeviceEnumerator, NULL, CLSCTX_ALL, &IID_IMMDeviceEnumerator, (void **)&liste));
    geraete();
    aufnehmen(eRender, AUDCLNT_STREAMFLAGS_LOOPBACK);
    /* Die leere Ausgabe des Testservers rechnet ohne Zuhörer zwei Sekunden voraus und weckt erst danach */
    Sleep(2100);
    spielen(1.0f);
    hoeren("WASAPI", 440, 0.25);
    spielen(0.5f);
    hoeren("WASAPI halb so laut", 440, 0.125);
    IAudioCaptureClient_Release(fang);
    IAudioClient_Release(mit);
    /* Das Mikrofon des Testservers hört die Ausgabe */
    aufnehmen(eCapture, 0);
    Sleep(200);
    wave();
    Sleep(150);
    hoeren("waveOut ueber das Mikrofon", 880, 0.5);
    MUSS(IAudioClient_Stop(mit));
    IAudioCaptureClient_Release(fang);
    IAudioClient_Release(mit);
    IMMDeviceEnumerator_Release(liste);

    UINT id = timeSetEvent(10, 0, takt_ruf, 9, TIME_PERIODIC | TIME_KILL_SYNCHRONOUS);
    Sleep(500);
    timeKillEvent(id);
    LONG bis = ticks;
    Sleep(50);
    printf("Takt %s, danach %ld\n", bis >= 30 && bis <= 55 ? "stimmt" : "falsch", ticks - bis);
    return 0;
}
