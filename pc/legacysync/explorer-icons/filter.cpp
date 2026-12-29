// The user-mode filter (UMDF 1.11, the framework Windows' own MTP driver
// uses) around icons.h: above WpdMtpDr in the same host process, so a fault
// stops the Axim's driver host, never Explorer.
#include "icons.h"
#include <wudfddi.h>
#include <PortableDeviceClassExtension.h>
#include <wrl/implements.h>
#include <vector>
using namespace Microsoft::WRL;
static HMODULE g_module;
static const CLSID CLSID_Filter = { 0x2a9c7d41, 0x5e13, 0x4b86, { 0xa2, 0x6f, 0x0d, 0x71, 0xc4, 0x3b, 0x95, 0xe8 } };
typedef RuntimeClassFlags<ClassicCom> Com;
// Windows' driver answers a storage's name from its cache or over the
// cable; past this Explorer gets its plain drive.
static const LONGLONG WAIT = -5 * 10000000LL;

class Filter : public RuntimeClass<Com, IQueueCallbackDeviceIoControl, FtmBase> {
    Icons icons; ComPtr<IWDFDriver> driver;
    // Not a reference: the device holds this object.
    IWDFDevice* device = nullptr;

    static void passOn(IWDFDevice* d, IWDFIoRequest* q) {
        ComPtr<IWDFIoTarget> t; d->GetDefaultIoTarget(&t);
        q->FormatUsingCurrentType();
        HRESULT hr = q->Send(t.Get(), WDF_REQUEST_SEND_OPTION_SEND_AND_FORGET, 0);
        if (FAILED(hr)) q->Complete(hr);
    }
    HRESULT ask(IWpdSerializer* ser, IWDFIoRequest* q, ULONG code, IPortableDeviceValues* in, ComPtr<IPortableDeviceValues>& got) {
        BYTE* raw = nullptr; DWORD n = 0;
        TRY(ser->GetBufferFromIPortableDeviceValues(in, &raw, &n));
        std::vector<BYTE> ib(raw, raw + n), ob(16384); CoTaskMemFree(raw);
        ComPtr<IWDFIoRequest> r; ComPtr<IWDFMemory> mi, mo; ComPtr<IWDFIoTarget> t; ComPtr<IWDFFile> f;
        TRY(device->CreateRequest(nullptr, nullptr, &r));
        struct Gone { ComPtr<IWDFIoRequest>& r; ~Gone() { r->DeleteWdfObject(); } } gone{ r };
        TRY(driver->CreatePreallocatedWdfMemory(ib.data(), ib.size(), nullptr, r.Get(), &mi));
        TRY(driver->CreatePreallocatedWdfMemory(ob.data(), ob.size(), nullptr, r.Get(), &mo));
        device->GetDefaultIoTarget(&t); q->GetFileObject(&f);
        TRY(t->FormatRequestForIoctl(r.Get(), code, f.Get(), mi.Get(), nullptr, mo.Get(), nullptr));
        TRY(r->Send(t.Get(), WDF_REQUEST_SEND_OPTION_SYNCHRONOUS | WDF_REQUEST_SEND_OPTION_TIMEOUT, WAIT));
        ComPtr<IWDFRequestCompletionParams> p; r->GetCompletionParams(&p); TRY(p->GetCompletionStatus());
        TRY(ser->GetIPortableDeviceValuesFromBuffer(ob.data(), (DWORD)p->GetInformation(), &got));
        HRESULT said = E_FAIL; TRY(got->GetErrorValue(WPD_PROPERTY_COMMON_HRESULT, &said)); return said;
    }
    HRESULT mine(IWDFIoRequest* q, ULONG code, SIZE_T ni, SIZE_T no, DWORD* written) {
        if (!IS_WPD_IOCTL(code) || !no || !icons.worth(ni)) return S_FALSE;
        ComPtr<IWDFMemory> mi, mo; q->GetInputMemory(&mi); q->GetOutputMemory(&mo); if (!mi || !mo) return S_FALSE;
        SIZE_T si, so; BYTE* bi = (BYTE*)mi->GetDataBuffer(&si); BYTE* bo = (BYTE*)mo->GetDataBuffer(&so);
        ComPtr<IWpdSerializer> ser; TRY(CoCreateInstance(CLSID_WpdSerializer, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&ser)));
        ComPtr<IPortableDeviceValues> in, out;
        TRY(ser->GetIPortableDeviceValuesFromBuffer(bi, (DWORD)si, &in));
        TRY(CoCreateInstance(CLSID_PortableDeviceValues, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&out)));
        HRESULT hr = icons.answer(in.Get(), out.Get(), [&](IPortableDeviceValues* a, ComPtr<IPortableDeviceValues>& b) { return ask(ser.Get(), q, code, a, b); });
        if (hr != S_OK) return hr;
        // METHOD_BUFFERED: the question's bytes and the answer's are one
        // buffer, so the answer is made whole first and written last.
        BYTE* raw = nullptr; DWORD n = 0; TRY(ser->GetBufferFromIPortableDeviceValues(out.Get(), &raw, &n));
        hr = n <= so ? S_OK : S_FALSE; if (hr == S_OK) { memcpy(bo, raw, n); *written = n; }
        CoTaskMemFree(raw); return hr;
    }
public:
    explicit Filter(IWDFDriver* d) : icons(g_module), driver(d) {}
    void at(IWDFDevice* d) { device = d; }
    IFACEMETHODIMP_(void) OnDeviceIoControl(IWDFIoQueue*, IWDFIoRequest* q, ULONG code, SIZE_T ni, SIZE_T no) override {
        DWORD written = 0; HRESULT hr;
        try { hr = mine(q, code, ni, no, &written); } catch (...) { hr = E_FAIL; }
        note("request, bytes in / result / bytes out", (long)ni, hr, (long)no);
        if (hr == S_OK) q->CompleteWithInformation(S_OK, written); else passOn(device, q);
    }
};
class Entry : public RuntimeClass<Com, IDriverEntry> {
public:
    IFACEMETHODIMP OnInitialize(IWDFDriver*) override { return S_OK; }
    IFACEMETHODIMP_(void) OnDeinitialize(IWDFDriver*) override {}
    IFACEMETHODIMP OnDeviceAdd(IWDFDriver* drv, IWDFDeviceInitialize* init) override {
        auto f = Make<Filter>(drv); if (!f) return E_OUTOFMEMORY;
        init->SetFilter(); init->SetLockingConstraint(None);
        ComPtr<IWDFDevice> d; TRY(drv->CreateDevice(init, static_cast<IQueueCallbackDeviceIoControl*>(f.Get()), &d));
        f->at(d.Get()); note("on the device", 0, 0, 0);
        // Only device-control requests stop here; the framework hands all
        // the rest (open, close, reads, power) straight down for a filter.
        ComPtr<IWDFIoQueue> q; TRY(d->CreateIoQueue(static_cast<IQueueCallbackDeviceIoControl*>(f.Get()), FALSE, WdfIoQueueDispatchParallel, FALSE, FALSE, &q));
        return d->ConfigureRequestDispatching(q.Get(), WdfRequestDeviceIoControl, TRUE);
    }
};
class Factory : public RuntimeClass<Com, IClassFactory> {
public:
    IFACEMETHODIMP CreateInstance(IUnknown* u, REFIID r, void** p) override { *p = nullptr; if (u) return CLASS_E_NOAGGREGATION; auto e = Make<Entry>(); return e ? e.CopyTo(r, p) : E_OUTOFMEMORY; }
    IFACEMETHODIMP LockServer(BOOL) override { return S_OK; }
};
STDAPI DllGetClassObject(REFCLSID c, REFIID r, void** p) { *p = nullptr; if (c != CLSID_Filter) return CLASS_E_CLASSNOTAVAILABLE; auto f = Make<Factory>(); return f ? f.CopyTo(r, p) : E_OUTOFMEMORY; }
STDAPI DllCanUnloadNow() { return S_FALSE; }
BOOL WINAPI DllMain(HMODULE m, DWORD why, void*) { if (why == DLL_PROCESS_ATTACH) { g_module = m; DisableThreadLibraryCalls(m); } return TRUE; }
