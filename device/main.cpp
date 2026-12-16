// CH-NetSDK 5.5, one camera per process. stdin is private to the parent.
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <atomic>
#ifdef _WIN32
#include <io.h>
#include <fcntl.h>
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#define tick() Sleep(200)
#else
#include <dlfcn.h>
#include <unistd.h>
#include <signal.h>
#include <poll.h>
#define tick() usleep(200000)
#endif
#include "NetSdk.h"

static std::atomic<unsigned> video_frames{1};
static void __stdcall on_frame(unsigned, unsigned char*, int size, RAWFRAME_INFO* info, void*) {
    if (info && info->nType <= 2 && size > 0)
        video_frames.fetch_add(1, std::memory_order_relaxed);
}

#ifdef _WIN32
static HMODULE library;
#define symbol(name) GetProcAddress(library, name)
#else
static void* library;
#define symbol(name) dlsym(library, name)
#endif

// Only operation names and numeric results go to the diagnostic pipe.
static int diagnostic(const char* operation, int code) {
    fprintf(stderr, "LVSDK %s %d\n", operation, code);
    fflush(stderr);
    return code;
}

// Use the vendor declarations for type checking, without linking its demo wrappers.
#define LOAD(name) auto name = reinterpret_cast<decltype(&NetClient_##name)>(symbol("NetClient_" #name)); if (!name) { diagnostic("Missing_" #name, -1); return 20; }

static bool field(char* dst, size_t capacity) {
    int n = getchar();
    return n > 0 && size_t(n) < capacity && fread(dst,1,n,stdin) == size_t(n);
}

// Negative length prefixes report progress or failure before SDK cleanup can block.
static void report(FILE* out, int code) {
    fwrite(&code, sizeof code, 1, out);
    fflush(out);
}

// The parent closes stdin on disconnect, even if the camera image is static.
static bool parent_disconnected() {
#ifdef _WIN32
    HANDLE input = reinterpret_cast<HANDLE>(_get_osfhandle(0));
    DWORD available = 0;
    if (PeekNamedPipe(input, nullptr, 0, nullptr, &available, nullptr)) return false;
    DWORD error = GetLastError();
    return error == ERROR_BROKEN_PIPE || error == ERROR_PIPE_NOT_CONNECTED;
#else
    pollfd input{STDIN_FILENO, POLLIN, 0};
    return poll(&input, 1, 0) > 0 && (input.revents & (POLLHUP | POLLERR));
#endif
}

#include "talk.hpp"

static int preview(FILE* out, LogonPara& login, int channel) {
    LOAD(SyncLogon);
    LOAD(Logoff);
    LOAD(SyncRealPlay);
    LOAD(StopRealPlay);
    LOAD(CapturePicData);
    report(out, -1);
    int id = SyncLogon(SERVER_NORMAL, &login, sizeof login);
    diagnostic("SyncLogon", id < 0 ? id : 0);
    if (id < 0) {
        report(out, id <= -300 && id >= -306 ? id : -306);
        if (id == -301 || id == -302) return 21;
        if (id == -303) return 22;
        if (id == -305) return 23;
        if (id == -300 || id == -304) return 24;
        return 25;
    }
    NetClientPara p{};
    p.iSize = sizeof p;
    p.tCltInfo.m_iServerID = id;
    p.tCltInfo.m_iChannelNo = channel;
    p.tCltInfo.m_iNetMode = NETMODE_TCP;
    p.tCltInfo.m_iTimeout = 10;
    p.pCbkRawFrm = on_frame;
    p.iIsForbidDecode = 0;
    p.iVideoRenderFlag = 1;
    unsigned stream = 0;
    report(out, -2);
    int play = SyncRealPlay(&stream, &p, sizeof p);
    diagnostic("SyncRealPlay", play);
    if (play != 0) {
        report(out, play == -307 ? -307 : -308);
        diagnostic("Logoff", Logoff(id));
        return 26;
    }
    report(out, -3);
    constexpr size_t capacity = 8 * 1024 * 1024;
    auto jpg = static_cast<unsigned char*>(malloc(capacity));
    if (!jpg) { diagnostic("StopRealPlay", StopRealPlay(stream, 0)); diagnostic("Logoff", Logoff(id)); return 27; }
    unsigned last = 1;
    // Some SDK builds decode without invoking the raw callback. Suppress
    // unchanged fallback grabs so a frozen frame cannot keep a stream alive.
    unsigned char* previous = nullptr;
    int previous_size = 0;
    int result = 24;
    bool first = true;
    bool capture_failed = false;
    talk::Sender sender;
    for (int missed = 0; missed < 40; ++missed) {
        tick();
        if (parent_disconnected()) { result = 0; break; }
        sender.update(out,id,channel);
        unsigned current = video_frames.load(std::memory_order_relaxed);
        const bool fresh_callback = current != last;
        if (!fresh_callback && last != 1) continue;
        last = current;
        int n = capacity;
        // CAPTURE_PICTURE_TYPE_JPG = 2 in AVPlaySdkTypes.h.
        int rc = CapturePicData(stream, 2, reinterpret_cast<char*>(jpg), &n);
        if (rc < 0 ||
            n < 4 || size_t(n) > capacity || jpg[0]!=255 || jpg[1]!=216 ||
            jpg[n-2]!=255 || jpg[n-1]!=217) {
            if (!capture_failed) diagnostic(rc < 0 ? "CapturePicData" : "InvalidJPEG", rc);
            capture_failed = true;
            result = 27;
            continue;
        }
        if (first || capture_failed) {
            diagnostic(fresh_callback ? "DecodedJPEG" : "FallbackJPEG", n);
            capture_failed = false;
            first = false;
        }
        if (!fresh_callback) {
            if (n == previous_size && memcmp(previous,jpg,n)==0) continue;
            if (!previous) previous = static_cast<unsigned char*>(malloc(capacity));
            if (!previous) { result = 27; break; }
            memcpy(previous,jpg,n);
            previous_size = n;
        }
        // A same-host little-endian length prefix followed by exactly one JPEG.
        if (fwrite(&n,4,1,out)!=1 || fwrite(jpg,1,n,out)!=size_t(n) || fflush(out)) {
            result = 0;
            break;
        }
        missed = -1;
        result = 24;
    }
    sender.finish();
    if (result) report(out, result == 27 ? -401 : -402);
    free(previous);
    free(jpg);
    diagnostic("StopRealPlay", StopRealPlay(stream, 0));
    diagnostic("Logoff", Logoff(id));
    return result;
}

int main() {
    // Keep SDK console output off the frame pipe.
#ifdef _WIN32
    _setmode(0, _O_BINARY);
    _setmode(1, _O_BINARY); // Prevent CRLF expansion in binary lengths and JPEG bytes.
    FILE* out = _fdopen(_dup(1), "wb");
    if (_dup2(2, 1) < 0) return 20;
#else
    FILE* out = fdopen(dup(1), "wb");
    if (dup2(2, 1) < 0) return 20;
    signal(SIGPIPE, SIG_IGN);
#endif
    LogonPara login{};
    login.iSize = sizeof login;
    strcpy(login.cCharSet,"UTF-8");
    unsigned short port;
    if (!out || !field(login.cNvsIP,sizeof login.cNvsIP) ||
        !field(login.cUserName,sizeof login.cUserName) ||
        !field(login.cUserPwd,sizeof login.cUserPwd) ||
        fread(&port,2,1,stdin)!=1 || !port) return 25;
    login.iNvsPort = port;
    int channel = getchar();
    if (channel < 0) return 25;
#ifdef _WIN32
    library = LoadLibraryW(L"NVSSDK.dll");
#else
    library = dlopen("./libnvssdk.so",RTLD_NOW | RTLD_GLOBAL);
#endif
    diagnostic("LoadLibrary", library ? 0 : -1);
    if (!library) return 20;
    LOAD(Startup_V4);
    LOAD(Cleanup);
    if (diagnostic("Startup_V4", Startup_V4(0,0,0)) != 0) return 20;
    int result = preview(out, login, channel);
    diagnostic("Cleanup", Cleanup());
    return result;
}
