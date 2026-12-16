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
    if (params.tCltInfo.m_iStreamNO != 0) notify();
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
    if (params.tCltInfo.m_iStreamNO != 0) notify();
    return 0;
}
}
