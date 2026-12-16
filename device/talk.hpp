#pragma once
#include <chrono>
#include <thread>
#include <cstdint>

// Header-only adapter used by the preview worker. The video loop remains
// the sole writer of the framed stdout protocol.
namespace talk {
enum Event {
    Sending = -10, Sent = -11, Missing = -12, InvalidAudio = -13,
    StartFailed = -14, InputFailed = -15, StopFailed = -16, Cancelled = -17
};
constexpr unsigned packet = 640; // 40 ms of mono PCM16LE at 8 kHz

// Only accept the canonical, bitexact PCM WAV produced by the packaging step.
static unsigned read_audio(unsigned char* data, unsigned capacity) {
    FILE* fp = fopen("gloves.wav", "rb");
    if (!fp) return 0;
    unsigned char header[44]{};
    unsigned size = 0;
    constexpr unsigned char format[] = {
        'W','A','V','E','f','m','t',' ',16,0,0,0,1,0,1,0,
        0x40,0x1f,0,0,0x80,0x3e,0,0,2,0,16,0,'d','a','t','a'
    };
    if (fread(header,1,sizeof header,fp)==sizeof header &&
        !memcmp(header,"RIFF",4) && !memcmp(header+8,format,sizeof format)) {
        memcpy(&size,header+40,4);
        if (size>capacity || size%2 || fread(data,1,size,fp)!=size) size=0;
    }
    fclose(fp);
    return size;
}

static int send_audio(int login, int channel, std::atomic<bool>& cancel) {
    auto start = reinterpret_cast<decltype(&NetClient_SycVoiceTalkStart)>(symbol("NetClient_SycVoiceTalkStart"));
    auto input = reinterpret_cast<decltype(&NetClient_SycVoiceTalkInputData)>(symbol("NetClient_SycVoiceTalkInputData"));
    auto stop = reinterpret_cast<decltype(&NetClient_SycVoiceTalkStop)>(symbol("NetClient_SycVoiceTalkStop"));
    if (!start || !input || !stop) return Missing;

    // One sender per worker. Pad the final packet with silence.
    static unsigned char samples[16000*15+packet];
    unsigned size = read_audio(samples,sizeof samples-packet);
    if (!size) return InvalidAudio;
    memset(samples+size,0,packet);
    NetVoiceTalkPara params{};
    params.iLogonId=login;
    params.iChannel=channel;
    params.iDataType=1;
    unsigned id=0;
    if (cancel) return Cancelled;
    if (diagnostic("SycVoiceTalkStart",start(&id,&params,sizeof params))<0) return StartFailed;

    NetVoiceTalkInput frame{};
    frame.iLogonId=login;
    frame.iChannel=channel;
    frame.iEncodeFlag=AUDIODATA_FLAG_PCM;
    frame.uiDataLen=packet;
    int result=Sent;
    using namespace std::chrono;
    auto next=steady_clock::now();
    for(unsigned pos=0;pos<size;pos+=packet) {
        if (cancel) {result=Cancelled;break;}
        frame.pucData=samples+pos;
        int rc=input(&frame,sizeof frame);
        if(rc<0) {
            diagnostic("SycVoiceTalkInputData",rc);
            result=InputFailed;
            break;
        }
        next+=milliseconds(40);
        if (next<steady_clock::now()) next=steady_clock::now();
        std::this_thread::sleep_until(next);
    }
    if(diagnostic("SycVoiceTalkStop",stop(id,nullptr,0))<0) return StopFailed;
    return result;
}

static bool pending() {
#ifdef _WIN32
    DWORD available=0;
    return PeekNamedPipe(reinterpret_cast<HANDLE>(_get_osfhandle(0)),nullptr,0,nullptr,&available,nullptr) && available;
#else
    pollfd fd{STDIN_FILENO,POLLIN,0};
    return poll(&fd,1,0)>0 && (fd.revents & POLLIN);
#endif
}

class Sender {
    std::atomic<bool> cancel{false};
    std::atomic<int> result{0};
    std::thread worker;
public:
    void update(FILE* out,int login,int channel) {
        if (int event=result.exchange(0)) {
            worker.join();
            report(out,event);
        }
        if (worker.joinable() || !pending()) return;
        int command=getchar();
        if(command!='D' && command!='C') return;
        int target=command=='D'?0x7fffffff:channel;
        report(out,Sending);
        worker=std::thread([this,login,target]{ result=send_audio(login,target,cancel); });
    }
    void finish() {
        cancel=true;
        if(worker.joinable()) worker.join();
    }
};
}
