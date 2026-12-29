// The UMDF 1.11 shell around axim.h: a root-made device, so no hardware.
#include "axim.h"
#include <wudfddi.h>
#include <portabledeviceclassextension.h>
#include <wrl/implements.h>
using namespace Microsoft::WRL;
HMODULE g_module;
static const CLSID CLSID_RpAxim = { 0x6d1f5b2e, 0x7c0a, 0x4f7e, { 0x9a, 0x3d, 0x51, 0x0b, 0x2c, 0x8e, 0x44, 0x17 } };
typedef RuntimeClassFlags<ClassicCom> Com;

class Device : public RuntimeClass<Com, IPnpCallbackHardware, IQueueCallbackDeviceIoControl, FtmBase> {
    ComPtr<IPortableDeviceClassExtension> ext; ComPtr<IWpdSerializer> ser; Axim axim;
public:
    IFACEMETHODIMP OnPrepareHardware(IWDFDevice* d) override {
        ComPtr<IPortableDeviceValues> o; ComPtr<IPortableDevicePropVariantCollection> t;
        TRY(CoCreateInstance(CLSID_WpdSerializer, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&ser)));
        TRY(CoCreateInstance(CLSID_PortableDeviceValues, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&o)));
        TRY(CoCreateInstance(CLSID_PortableDevicePropVariantCollection, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&t)));
        PROPVARIANT pv; PropVariantInit(&pv); pv.vt = VT_CLSID; pv.puuid = (CLSID*)&WPD_CONTENT_TYPE_FOLDER; TRY(t->Add(&pv));
        TRY(o->SetIPortableDevicePropVariantCollectionValue(WPD_CLASS_EXTENSION_OPTIONS_SUPPORTED_CONTENT_TYPES, t.Get()));
        TRY(CoCreateInstance(__uuidof(PortableDeviceClassExtension), nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&ext)));
        return ext->Initialize(d, o.Get());
    }
    IFACEMETHODIMP OnReleaseHardware(IWDFDevice*) override { if (ext) { ext->Uninitialize(); ext.Reset(); } return S_OK; }
    IFACEMETHODIMP_(void) OnDeviceIoControl(IWDFIoQueue*, IWDFIoRequest* q, ULONG code, SIZE_T, SIZE_T) override {
        DWORD written = 0; HRESULT hr = IS_WPD_IOCTL(code) ? message(q, &written) : HRESULT_FROM_WIN32(ERROR_NOT_SUPPORTED);
        q->CompleteWithInformation(hr, written);
    }
    HRESULT message(IWDFIoRequest* q, DWORD* written) {
        ComPtr<IWDFMemory> mi, mo; q->GetInputMemory(&mi); q->GetOutputMemory(&mo); if (!mi || !mo) return E_INVALIDARG;
        SIZE_T ni, no; BYTE* bi = (BYTE*)mi->GetDataBuffer(&ni); BYTE* bo = (BYTE*)mo->GetDataBuffer(&no);
        ComPtr<IPortableDeviceValues> in, out;
        TRY(ser->GetIPortableDeviceValuesFromBuffer(bi, (DWORD)ni, &in));
        TRY(CoCreateInstance(CLSID_PortableDeviceValues, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&out)));
        TRY(axim.dispatch(in.Get(), out.Get()));
        return ser->WriteIPortableDeviceValuesToBuffer((DWORD)no, out.Get(), bo, written);
    }
};
class Entry : public RuntimeClass<Com, IDriverEntry> {
public:
    IFACEMETHODIMP OnInitialize(IWDFDriver*) override { return S_OK; }
    IFACEMETHODIMP_(void) OnDeinitialize(IWDFDriver*) override {}
    IFACEMETHODIMP OnDeviceAdd(IWDFDriver* drv, IWDFDeviceInitialize* init) override {
        auto dev = Make<Device>(); if (!dev) return E_OUTOFMEMORY;
        init->SetLockingConstraint(WdfDeviceLevel);
        ComPtr<IWDFDevice> d; TRY(drv->CreateDevice(init, static_cast<IPnpCallbackHardware*>(dev.Get()), &d));
        ComPtr<IWDFIoQueue> q; return d->CreateIoQueue(static_cast<IPnpCallbackHardware*>(dev.Get()), TRUE, WdfIoQueueDispatchSequential, TRUE, FALSE, &q);
    }
};
class Factory : public RuntimeClass<Com, IClassFactory> {
public:
    IFACEMETHODIMP CreateInstance(IUnknown* u, REFIID r, void** p) override { *p = nullptr; if (u) return CLASS_E_NOAGGREGATION; auto e = Make<Entry>(); return e ? e.CopyTo(r, p) : E_OUTOFMEMORY; }
    IFACEMETHODIMP LockServer(BOOL) override { return S_OK; }
};
STDAPI DllGetClassObject(REFCLSID c, REFIID r, void** p) { *p = nullptr; if (c != CLSID_RpAxim) return CLASS_E_CLASSNOTAVAILABLE; auto f = Make<Factory>(); return f ? f.CopyTo(r, p) : E_OUTOFMEMORY; }
STDAPI DllCanUnloadNow() { return S_FALSE; }
BOOL WINAPI DllMain(HMODULE m, DWORD why, void*) { if (why == DLL_PROCESS_ATTACH) { g_module = m; DisableThreadLibraryCalls(m); } return TRUE; }
