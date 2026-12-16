// Test-only library for a separate test directory. Never ship as the real SDK.
#include <cstdio>
#include <cstring>
#include <cstdlib>
#include "NetClientTypes.h"
static NetClientPara params;
static RAWFRAME_INFO info{};
static void notify() {
    unsigned char byte = 0;
    params.pCbkRawFrm(1,&byte,1,&info,nullptr);
}
extern "C" {
int NetClient_Startup_V4(int,int,int) { return 0; }
int NetClient_Cleanup() { return 0; }
int NetClient_SyncLogon(int,void* input,int) {
    auto p = static_cast<LogonPara*>(input);
    if (p->iNvsPort == 3001) return -304;
    if (strcmp(p->cUserPwd,"test") != 0) return -302;
    return 1;
}
int NetClient_Logoff(int) { return 0; }
int NetClient_SyncRealPlay(unsigned* stream,NetClientPara* p,int) {
    if(p->tCltInfo.m_iChannelNo!=0) return -308;
    *stream=1;
    params=*p;
    notify();
    return 0;
}
int NetClient_StopRealPlay(unsigned,int) { return 0; }
int NetClient_CapturePicData(unsigned,int,char* data,int* size) {
    if (FILE* flag=fopen("crash","r")) {
        fclose(flag);
        remove("crash");
        std::_Exit(50);
    }
    FILE* fp=fopen("fixture.jpg","rb");
    if(!fp) return -1;
    *size=static_cast<int>(fread(data,1,*size,fp));
    fclose(fp);
    notify();
    return 0;
}
}

// Test-only talk channel. Check the actual packet data, timing and cleanup.
#include <chrono>
static bool opened;
static int count;
static int selected;
static std::chrono::steady_clock::time_point began;
static bool fail_once(const char* file) {
    if(FILE* f=fopen(file,"r")) {
        fclose(f);
        remove(file);
        return true;
    }
    return false;
}
extern "C" {
int NetClient_SycVoiceTalkStart(unsigned* id, NetVoiceTalkPara* p,int size) {
    if(opened || size!=sizeof(*p) || p->iLogonId!=1 || p->iDataType!=1 ||
       (p->iChannel!=0x7fffffff && p->iChannel!=0)) return -90;
    if(fail_once("fail_open")) return -91;
    opened=true;
    selected=p->iChannel;
    *id=72;
    count=0;
    began=std::chrono::steady_clock::now();
    return 0;
}
int NetClient_SycVoiceTalkInputData(NetVoiceTalkInput* p,int size) {
    if(!opened || p->iLogonId!=1 || p->iChannel!=selected || size!=sizeof(*p) ||
       p->uiDataLen!=640 || p->iEncodeFlag!=0 || !memcmp(p->pucData,"RIFF",4)) return -92;
    if(fail_once("fail_send"))return -93;
    ++count;
    return 0;
}
int NetClient_SycVoiceTalkStop(unsigned id, void*,int) {
    if(!opened || id!=72) return -94;
    opened=false;
    if(count>0 && (count!=132 || std::chrono::steady_clock::now()-began<std::chrono::seconds(5)))return -95;
    return 0;
}
}
