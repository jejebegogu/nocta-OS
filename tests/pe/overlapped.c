/* Überlappte E/A: Dateien, benannte Pipes, Completion Port, Abschlussroutinen, Netzwerk
 * (ConnectEx, WSASend/WSARecv), Abbrechen und Ordnerüberwachung. */
#include <winsock2.h>
#include <mswsock.h>
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define CHECK(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s (LastError=%lu)\n", __LINE__, #c, GetLastError()); return 1; } } while (0)

static DWORD apc_error = 99, apc_bytes;
static VOID CALLBACK done(DWORD err, DWORD n, LPOVERLAPPED ov) { (void)ov; apc_error = err; apc_bytes = n; }

static DWORD WINAPI client(LPVOID name) {
    char b[16]; DWORD n;
    if (!WaitNamedPipeA(name, 2000)) return 1;
    HANDLE h = CreateFileA(name, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    if (h == INVALID_HANDLE_VALUE) return 2;
    if (!WriteFile(h, "frage", 5, &n, NULL) || n != 5) return 3;
    if (!ReadFile(h, b, sizeof b, &n, NULL) || n != 7 || memcmp(b, "antwort", 7)) return 4;
    CloseHandle(h);
    return 0;
}

int main(void) {
    char buf[64]; DWORD n, code; ULONG_PTR key; OVERLAPPED *got;
    HANDLE ev = CreateEventA(NULL, TRUE, FALSE, NULL);

    /* Datei: Offset aus OVERLAPPED, Ende meldet ERROR_HANDLE_EOF */
    HANDLE f = CreateFileA("ov.txt", GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_FLAG_OVERLAPPED, NULL);
    CHECK(f != INVALID_HANDLE_VALUE);
    OVERLAPPED ov = {0}; ov.hEvent = ev; ov.Offset = 3;
    CHECK(WriteFile(f, "hallo", 5, NULL, &ov) || GetLastError() == ERROR_IO_PENDING);
    CHECK(GetOverlappedResult(f, &ov, &n, TRUE) && n == 5);
    ov.Offset = 4;
    CHECK(ReadFile(f, buf, sizeof buf, NULL, &ov) || GetLastError() == ERROR_IO_PENDING);
    CHECK(GetOverlappedResult(f, &ov, &n, TRUE) && n == 4 && !memcmp(buf, "allo", 4));
    ov.Offset = 100;
    CHECK(!ReadFile(f, buf, 4, NULL, &ov) || !GetOverlappedResult(f, &ov, &n, TRUE));
    CHECK(GetLastError() == ERROR_HANDLE_EOF);
    memset(&ov, 0, sizeof ov);
    CHECK(ReadFileEx(f, buf, 8, &ov, done) && apc_error == 99);
    CHECK(SleepEx(1000, TRUE) == WAIT_IO_COMPLETION && apc_error == 0 && apc_bytes == 8);
    CloseHandle(f); DeleteFileA("ov.txt");
    printf("datei=ok\n");

    /* Benannte Pipe an einem Completion Port */
    char name[64]; sprintf(name, "\\\\.\\pipe\\nocta-test-%lu", GetCurrentProcessId());
    HANDLE p = CreateNamedPipeA(name, PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, PIPE_TYPE_BYTE, 1, 4096, 4096, 0, NULL);
    CHECK(p != INVALID_HANDLE_VALUE);
    CHECK(CreateNamedPipeA(name, PIPE_ACCESS_DUPLEX, 0, 1, 0, 0, 0, NULL) == INVALID_HANDLE_VALUE && GetLastError() == ERROR_PIPE_BUSY);
    HANDLE port = CreateIoCompletionPort(p, NULL, 42, 0);
    CHECK(port && !GetQueuedCompletionStatus(port, &n, &key, &got, 0) && !got && GetLastError() == WAIT_TIMEOUT);
    memset(&ov, 0, sizeof ov);
    CHECK(!ConnectNamedPipe(p, &ov) && GetLastError() == ERROR_IO_PENDING);
    HANDLE t = CreateThread(NULL, 0, client, name, 0, NULL);
    CHECK(GetQueuedCompletionStatus(port, &n, &key, &got, 5000) && got == &ov && key == 42);
    CHECK(ReadFile(p, buf, sizeof buf, NULL, &ov) || GetLastError() == ERROR_IO_PENDING);
    CHECK(GetQueuedCompletionStatus(port, &n, &key, &got, 5000) && n == 5 && !memcmp(buf, "frage", 5));
    CHECK(WriteFile(p, "antwort", 7, NULL, &ov) || GetLastError() == ERROR_IO_PENDING);
    CHECK(GetQueuedCompletionStatus(port, &n, &key, &got, 5000) && n == 7);
    CHECK(WaitForSingleObject(t, 5000) == WAIT_OBJECT_0 && GetExitCodeThread(t, &code) && code == 0);
    CHECK(!ReadFile(p, buf, 4, NULL, &ov));
    if (GetLastError() == ERROR_IO_PENDING) CHECK(!GetQueuedCompletionStatus(port, &n, &key, &got, 5000));
    CHECK(GetLastError() == ERROR_BROKEN_PIPE);
    CloseHandle(p);
    CHECK(PostQueuedCompletionStatus(port, 7, 8, &ov) && GetQueuedCompletionStatus(port, &n, &key, &got, 0) && n == 7 && key == 8);
    CHECK(CreateFileA(name, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL) == INVALID_HANDLE_VALUE && GetLastError() == ERROR_FILE_NOT_FOUND);
    printf("pipe=ok\n");

    /* Abbrechen eines wartenden Lesevorgangs */
    p = CreateNamedPipeA(name, PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE, 1, 0, 0, 0, NULL);
    HANDLE c = CreateFileA(name, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    CHECK(c != INVALID_HANDLE_VALUE);
    memset(&ov, 0, sizeof ov); ov.hEvent = ev;
    CHECK(!ReadFile(p, buf, 4, NULL, &ov) && GetLastError() == ERROR_IO_PENDING);
    CHECK(CancelIoEx(p, &ov) && !GetOverlappedResult(p, &ov, &n, TRUE) && GetLastError() == ERROR_OPERATION_ABORTED);
    /* Nachrichten: zu kleiner Puffer liefert ERROR_MORE_DATA und den Rest danach */
    CHECK(WriteFile(c, "abcdef", 6, &n, NULL) && WriteFile(c, "xy", 2, &n, NULL));
    CHECK(!ReadFile(p, buf, 4, NULL, &ov) && GetLastError() == ERROR_MORE_DATA);
    CHECK(ReadFile(p, buf, 64, NULL, &ov) && GetOverlappedResult(p, &ov, &n, TRUE) && n == 2 && !memcmp(buf, "ef", 2));
    CHECK(PeekNamedPipe(p, buf, 64, &n, &code, NULL) && n == 2 && !memcmp(buf, "xy", 2));
    CloseHandle(c); CloseHandle(p);
    printf("abbrechen=ok\n");

    /* Netzwerk */
    WSADATA wd; CHECK(WSAStartup(MAKEWORD(2, 2), &wd) == 0);
    SOCKET l = WSASocketW(AF_INET, SOCK_STREAM, IPPROTO_TCP, NULL, 0, WSA_FLAG_OVERLAPPED);
    SOCKET s = WSASocketW(AF_INET, SOCK_STREAM, IPPROTO_TCP, NULL, 0, WSA_FLAG_OVERLAPPED);
    struct sockaddr_in a = {0}; int al = sizeof a;
    a.sin_family = AF_INET; a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    CHECK(bind(l, (void *)&a, sizeof a) == 0 && listen(l, 4) == 0 && getsockname(l, (void *)&a, &al) == 0);
    struct sockaddr_in any = {0}; any.sin_family = AF_INET;
    CHECK(bind(s, (void *)&any, sizeof any) == 0);
    GUID g = WSAID_CONNECTEX; LPFN_CONNECTEX ConnectExP = NULL;
    CHECK(WSAIoctl(s, SIO_GET_EXTENSION_FUNCTION_POINTER, &g, sizeof g, &ConnectExP, sizeof ConnectExP, &n, NULL, NULL) == 0 && ConnectExP);
    CHECK(CreateIoCompletionPort((HANDLE)s, port, 9, 0) == port);
    memset(&ov, 0, sizeof ov);
    CHECK(ConnectExP(s, (void *)&a, sizeof a, "huhu", 4, NULL, &ov) || WSAGetLastError() == WSA_IO_PENDING);
    CHECK(GetQueuedCompletionStatus(port, &n, &key, &got, 5000) && n == 4 && key == 9);
    SOCKET k = accept(l, NULL, NULL);
    CHECK(k != INVALID_SOCKET && recv(k, buf, sizeof buf, 0) == 4 && !memcmp(buf, "huhu", 4));
    WSABUF wb = {sizeof buf, buf}; DWORD fl = 0;
    CHECK(WSARecv(s, &wb, 1, NULL, &fl, &ov, NULL) == SOCKET_ERROR && WSAGetLastError() == WSA_IO_PENDING);
    CHECK(send(k, "tach", 4, 0) == 4);
    CHECK(GetQueuedCompletionStatus(port, &n, &key, &got, 5000) && n == 4 && !memcmp(buf, "tach", 4));
    closesocket(k); closesocket(s); closesocket(l);
    printf("netz=ok\n");

    /* Ordner beobachten */
    CreateDirectoryA("wacht", NULL);
    HANDLE d = CreateFileA("wacht", FILE_LIST_DIRECTORY, 7, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, NULL);
    CHECK(d != INVALID_HANDLE_VALUE);
    DWORD info[256]; memset(&ov, 0, sizeof ov); ov.hEvent = ev;
    CHECK(ReadDirectoryChangesW(d, info, sizeof info, TRUE, FILE_NOTIFY_CHANGE_FILE_NAME, NULL, &ov, NULL));
    CloseHandle(CreateFileA("wacht\\neu", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL));
    CHECK(GetOverlappedResult(d, &ov, &n, TRUE) && n == 12 + 6);
    CHECK(info[1] == FILE_ACTION_ADDED && info[2] == 6 && !memcmp(&info[3], L"neu", 6));
    MoveFileA("wacht\\neu", "wacht\\alt"); Sleep(50);
    CHECK(ReadDirectoryChangesW(d, info, sizeof info, TRUE, FILE_NOTIFY_CHANGE_FILE_NAME, NULL, &ov, NULL));
    CHECK(GetOverlappedResult(d, &ov, &n, TRUE) && info[1] == FILE_ACTION_RENAMED_OLD_NAME && info[info[0] / 4 + 1] == FILE_ACTION_RENAMED_NEW_NAME);
    CloseHandle(d); DeleteFileA("wacht\\alt"); RemoveDirectoryA("wacht");
    printf("ordner=ok\nfertig\n");
    return 0;
}
