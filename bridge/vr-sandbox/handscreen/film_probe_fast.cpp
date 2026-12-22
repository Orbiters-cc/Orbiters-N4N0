// Sandbox film probe with small frames (batch 1207 sandbox preflight). Development instrumentation, never installed.
// The sandbox's motion-probe.exe keeps every eye frame at the native render size in memory (2 GiB cap: ~10 frames
// at 3168x3456, ~27 at 2112x2304) and writes 12-14 MB PNGs. This one keeps frames downscaled (box filter) and/or one
// eye, and writes JPEGs, so 30-120 frames fit and the evidence stays small (STANDARD "Evidence is small").
//
//   film-probe.exe <prefix> <frames 3..240> <seconds 0..60> [scale 1..4 = 2] [eyes left|both = left] [jpeg quality 1..100, 0 = PNG = 90]
//
// Output: <prefix>-NNN-left.jpg (and -right), <prefix>-motion.jsonl (same keys as motion-probe's manifest, plus
// "scale", "width", "height"). stdout: {"ready":true} when sampling starts, a summary JSON line at the end.
#define wmain unused_probe_main
#include "probe.cpp"
#undef wmain
#include <fstream>
#include <iomanip>
#include <chrono>
#include <thread>
#include <ocidl.h>

static double now_s(){LARGE_INTEGER c,f;QueryPerformanceCounter(&c);QueryPerformanceFrequency(&f);return double(c.QuadPart)/f.QuadPart;}
static void matrix34(std::ostream &out,const vr::HmdMatrix34_t &m){out<<"[";for(int i=0;i<3;++i)for(int j=0;j<4;++j){if(i||j)out<<",";out<<m.m[i][j];}out<<"]";}
static std::string to_utf8(const std::wstring &s){int n=WideCharToMultiByte(CP_UTF8,0,s.data(),int(s.size()),nullptr,0,nullptr,nullptr);std::string r(n,0);WideCharToMultiByte(CP_UTF8,0,s.data(),int(s.size()),r.data(),n,nullptr,nullptr);return r;}

static Pixels shrink(const Pixels &in,unsigned scale){
    if(scale<=1)return in;
    Pixels out{in.width/scale,in.height/scale,in.format,{}};
    out.rgba.resize(size_t(out.width)*out.height*4);
    const unsigned area=scale*scale;
    for(unsigned y=0;y<out.height;++y)for(unsigned x=0;x<out.width;++x){
        unsigned sum[3]={0,0,0};
        for(unsigned dy=0;dy<scale;++dy){const unsigned char *row=in.rgba.data()+(size_t(y*scale+dy)*in.width+x*scale)*4;for(unsigned dx=0;dx<scale;++dx){sum[0]+=row[dx*4];sum[1]+=row[dx*4+1];sum[2]+=row[dx*4+2];}}
        unsigned char *d=out.rgba.data()+(size_t(y)*out.width+x)*4;d[0]=(unsigned char)(sum[0]/area);d[1]=(unsigned char)(sum[1]/area);d[2]=(unsigned char)(sum[2]/area);d[3]=255;
    }
    return out;
}

// The mirror read and box-averaged straight from the mapped copy, on 8 threads (hand-screen turn, 2026-12-21): at 5036x5500 the
// one-thread copy and average took 100 ms a frame, so a film asked at 15 a second ran at 9. The same pixels as shrink(read_pixels()).
static Pixels read_shrunk(ID3D11Device *dev,ID3D11DeviceContext *ctx,ID3D11Texture2D *texture,unsigned scale,double *copied_at){
    static ComPtr<ID3D11Texture2D> stage;D3D11_TEXTURE2D_DESC desc;texture->GetDesc(&desc);desc.Usage=D3D11_USAGE_STAGING;desc.BindFlags=0;desc.MiscFlags=0;desc.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    if(!stage)check(dev->CreateTexture2D(&desc,nullptr,&stage));
    ctx->CopyResource(stage.Get(),texture);D3D11_MAPPED_SUBRESOURCE data{};check(ctx->Map(stage.Get(),0,D3D11_MAP_READ,0,&data));*copied_at=now_s();
    const bool bgra=desc.Format==DXGI_FORMAT_B8G8R8A8_UNORM||desc.Format==DXGI_FORMAT_B8G8R8A8_UNORM_SRGB||desc.Format==DXGI_FORMAT_B8G8R8A8_TYPELESS;
    const bool rgb=desc.Format==DXGI_FORMAT_R8G8B8A8_UNORM||desc.Format==DXGI_FORMAT_R8G8B8A8_UNORM_SRGB||desc.Format==DXGI_FORMAT_R8G8B8A8_TYPELESS;
    if(!bgra&&!rgb){ctx->Unmap(stage.Get(),0);throw std::runtime_error("Unsupported mirror format "+std::to_string(desc.Format));}
    Pixels out{desc.Width/scale,desc.Height/scale,desc.Format,{}};out.rgba.resize(size_t(out.width)*out.height*4);
    const unsigned area=scale*scale,r0=bgra?2:0,b0=bgra?0:2;std::vector<std::thread> pool;
    for(unsigned part=0;part<8;++part)pool.emplace_back([&,part]{
        for(unsigned y=out.height*part/8;y<out.height*(part+1)/8;++y)for(unsigned x=0;x<out.width;++x){
            unsigned sum[3]={0,0,0};
            for(unsigned dy=0;dy<scale;++dy){const unsigned char *row=(const unsigned char*)data.pData+size_t(y*scale+dy)*data.RowPitch+size_t(x)*scale*4;for(unsigned dx=0;dx<scale;++dx){sum[0]+=row[dx*4+r0];sum[1]+=row[dx*4+1];sum[2]+=row[dx*4+b0];}}
            unsigned char *d=out.rgba.data()+(size_t(y)*out.width+x)*4;d[0]=(unsigned char)(sum[0]/area);d[1]=(unsigned char)(sum[1]/area);d[2]=(unsigned char)(sum[2]/area);d[3]=255;
        }
    });
    for(auto &t:pool)t.join();
    ctx->Unmap(stage.Get(),0);return out;
}

static void write_jpeg(const wchar_t *path,const Pixels &pixels,int quality){
    ComPtr<IWICImagingFactory> factory;check(CoCreateInstance(CLSID_WICImagingFactory,nullptr,CLSCTX_INPROC_SERVER,IID_PPV_ARGS(&factory)));
    ComPtr<IWICStream> stream;check(factory->CreateStream(&stream));check(stream->InitializeFromFilename(path,GENERIC_WRITE));
    ComPtr<IWICBitmapEncoder> encoder;check(factory->CreateEncoder(GUID_ContainerFormatJpeg,nullptr,&encoder));check(encoder->Initialize(stream.Get(),WICBitmapEncoderNoCache));
    ComPtr<IWICBitmapFrameEncode> frame;ComPtr<IPropertyBag2> props;check(encoder->CreateNewFrame(&frame,&props));
    PROPBAG2 option{};option.pstrName=const_cast<LPOLESTR>(L"ImageQuality");VARIANT value;VariantInit(&value);value.vt=VT_R4;value.fltVal=quality/100.0f;
    check(props->Write(1,&option,&value));check(frame->Initialize(props.Get()));check(frame->SetSize(pixels.width,pixels.height));
    auto format=GUID_WICPixelFormat24bppBGR;check(frame->SetPixelFormat(&format));
    if(!IsEqualGUID(format,GUID_WICPixelFormat24bppBGR))throw std::runtime_error("JPEG encoder selected an unsupported pixel format");
    std::vector<unsigned char> bgr(size_t(pixels.width)*pixels.height*3);
    for(size_t i=0,n=size_t(pixels.width)*pixels.height;i<n;++i){bgr[i*3]=pixels.rgba[i*4+2];bgr[i*3+1]=pixels.rgba[i*4+1];bgr[i*3+2]=pixels.rgba[i*4];}
    check(frame->WritePixels(pixels.height,pixels.width*3,(UINT)bgr.size(),bgr.data()));check(frame->Commit());check(encoder->Commit());
}

int wmain(int argc,wchar_t **argv){
    if(argc<4||argc>7){std::cerr<<"usage: film-probe <prefix> <frames 3..240> <seconds> [scale 1..4] [left|both] [jpeg quality 1..100, 0 = PNG]";return 2;}
    const int frames=_wtoi(argv[2]);const double duration=_wtof(argv[3]);
    const unsigned scale=argc>4?(unsigned)_wtoi(argv[4]):2;
    const bool both=argc>5&&std::wstring(argv[5])==L"both";
    const int quality=argc>6?_wtoi(argv[6]):90;
    if(frames<3||frames>240||duration<=0||duration>60||scale<1||scale>4||quality<0||quality>100){std::cerr<<"bad arguments";return 2;}
    CoInitializeEx(nullptr,COINIT_MULTITHREADED);vr::EVRInitError error;
    auto system=vr::VR_Init(&error,vr::VRApplication_Background);
    if(error!=vr::VRInitError_None){std::cerr<<vr::VR_GetVRInitErrorAsEnglishDescription(error);return 3;}
    ID3D11ShaderResourceView *views[2]={};
    const int eyes=both?2:1;
    try{
        ComPtr<ID3D11Device> dev;ComPtr<ID3D11DeviceContext> ctx;D3D_FEATURE_LEVEL level;
        check(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_HARDWARE,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&dev,&level,&ctx));
        ComPtr<ID3D11Texture2D> textures[2];
        for(int eye=0;eye<eyes;++eye){auto result=vr::VRCompositor()->GetMirrorTextureD3D11((vr::EVREye)eye,dev.Get(),(void**)&views[eye]);if(result!=vr::VRCompositorError_None)throw std::runtime_error("mirror error "+std::to_string(result));ComPtr<ID3D11Resource> res;views[eye]->GetResource(&res);check(res.As(&textures[eye]));}
        Sleep(250);
        const std::wstring prefix=argv[1];std::ofstream log(prefix+L"-motion.jsonl");if(!log)throw std::runtime_error("cannot create motion manifest");log<<std::setprecision(12);
        std::cout<<"{\"ready\":true}"<<std::endl;
        struct Pending{std::wstring path;Pixels pixels;};
        std::vector<Pending> pending;pending.reserve(size_t(frames)*eyes);
        size_t bytes=0;double worst_gap=0,last=0;unsigned width=0,height=0;
        const double began=now_s();
        for(int frame=0;frame<frames;++frame){
            double target=began+duration*frame/(frames-1);while(now_s()<target)std::this_thread::sleep_for(std::chrono::milliseconds(1));
            for(int eye=0;eye<eyes;++eye){
                auto before=now_s();if(last>0&&eye==0)worst_gap=std::max(worst_gap,before-last);if(eye==0)last=before;
                vr::Compositor_FrameTiming timing{};timing.m_nSize=sizeof(timing);vr::VRCompositor()->GetFrameTiming(&timing);
                vr::TrackedDevicePose_t poses[64];system->GetDeviceToAbsoluteTrackingPose(vr::TrackingUniverseStanding,0,poses,64);
                log<<"{\"frame\":"<<frame<<",\"eye\":"<<eye<<",\"before_qpc\":"<<before<<",\"compositor_frame\":"<<timing.m_nFrameIndex<<",\"head\":";matrix34(log,poses[0].mDeviceToAbsoluteTracking);
                log<<",\"hands\":[";
                for(int k=0;k<2;++k){if(k)log<<",";auto index=system->GetTrackedDeviceIndexForControllerRole(k?vr::TrackedControllerRole_RightHand:vr::TrackedControllerRole_LeftHand);if(index>=64||!poses[index].bPoseIsValid)log<<"null";else matrix34(log,poses[index].mDeviceToAbsoluteTracking);}
                log<<"]";
                double copied=0;
                auto pixels=read_shrunk(dev.Get(),ctx.Get(),textures[eye].Get(),scale,&copied);
                width=pixels.width;height=pixels.height;
                bytes+=pixels.rgba.size();
                if(bytes>size_t(2)*1024*1024*1024)throw std::runtime_error("Capture exceeds 2 GiB raw memory budget; reduce frames or raise the scale");
                wchar_t suffix[64];swprintf_s(suffix,L"-%03d-%s.%s",frame,eye?L"right":L"left",quality?L"jpg":L"png");std::wstring path=prefix+suffix;
                pending.push_back({path,std::move(pixels)});
                log<<",\"scale\":"<<scale<<",\"width\":"<<width<<",\"height\":"<<height<<",\"copied_qpc\":"<<copied<<",\"done_qpc\":"<<now_s()<<",\"path\":"<<std::quoted(to_utf8(path))<<"}"<<std::endl;
            }
        }
        const double sampled=now_s()-began;
        // Encoding stays outside the timed sampling interval.
        for(auto &item:pending){if(quality)write_jpeg(item.path.c_str(),item.pixels,quality);else write_png(item.path.c_str(),item.pixels);item.pixels.rgba.clear();item.pixels.rgba.shrink_to_fit();}
        for(auto view:views)if(view)vr::VRCompositor()->ReleaseMirrorTextureD3D11(view);
        std::cout<<"{\"frames\":"<<frames<<",\"eyes\":"<<eyes<<",\"width\":"<<width<<",\"height\":"<<height<<",\"scale\":"<<scale<<",\"sampled_s\":"<<sampled<<",\"worst_gap_s\":"<<worst_gap<<",\"raw_mb\":"<<bytes/1048576<<"}"<<std::endl;
        vr::VR_Shutdown();return 0;
    }catch(const std::exception &e){std::cerr<<e.what();for(auto view:views)if(view)vr::VRCompositor()->ReleaseMirrorTextureD3D11(view);vr::VR_Shutdown();return 4;}
}
