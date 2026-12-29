// wmv_encode <in.yuv> <width> <height> <kbit/s> <out.rcv> [NAME=number]...
//
// Windows' own Windows Media Video 9 encoder with its switches (the
// MFPKEY_ names below), for films with the tools its ordinary use leaves
// out: B pictures, overlap, uneven steps, a fade. The input is I420, 30
// pictures a second; the output SMPTE's test bitstream, which FFmpeg reads
// and puts into a .wmv as it is (tools/video/wmv_films.py).

#include <windows.h>
#include <dmo.h>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mftransform.h>
#include <propsys.h>
#include <uuids.h>
#include <wmcodecdsp.h>

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

static void must(HRESULT r, const char* what) {
    if (FAILED(r)) {
        fprintf(stderr, "%s: %08lx\n", what, (unsigned long)r);
        exit(1);
    }
}

struct Name {
    const char* name;
    const PROPERTYKEY& key;
};

static const Name NAMES[] = {
    {"BFRAMES", MFPKEY_NUMBFRAMES},
    {"OVERLAP", MFPKEY_FORCEOVERLAP},
    {"DQUANT", MFPKEY_DQUANTOPTION},
    {"DQSTRENGTH", MFPKEY_DQUANTSTRENGTH},
    {"PERCEPTUAL", MFPKEY_PERCEPTUALOPTLEVEL},
    {"RANGE", MFPKEY_RANGEREDUX},
    {"LOOKAHEAD", MFPKEY_LOOKAHEAD},
    {"FILTER", MFPKEY_LOOPFILTER},
    {"SEARCH", MFPKEY_MOTIONSEARCHLEVEL},
    {"REACH", MFPKEY_MOTIONSEARCHRANGE},
    {"COMPLEXITY", MFPKEY_COMPLEXITYEX},
    {"QUALITY", MFPKEY_VBRQUALITY},
    {"VBR", MFPKEY_VBRENABLED},
    {"SMOOTH", MFPKEY_VTYPE},
};

int main(int argc, char** argv) {
    if (argc < 6) {
        fprintf(stderr, "wmv_encode <in.yuv> <width> <height> <kbit/s> <out.rcv> [NAME=number]...\n");
        return 2;
    }
    const UINT32 w = atoi(argv[2]), h = atoi(argv[3]), rate = atoi(argv[4]) * 1000;
    must(CoInitializeEx(nullptr, COINIT_MULTITHREADED), "COM");
    must(MFStartup(MF_VERSION), "Media Foundation");
    IMFTransform* mft;
    // Windows Media 8 (its "J" key pictures, which nothing else makes) and 7
    // by WMV_KIND=WMV2 or WMV1; WMV_LIST=1 says what there is.
    const char* kind = getenv("WMV_KIND") ? getenv("WMV_KIND") : "WMV3";
    const bool list = getenv("WMV_LIST") != nullptr;
    static const GUID EIGHT = {0x7e320092, 0x596a, 0x41b2, {0xbb, 0xeb, 0x17, 0x5d, 0x10, 0x50, 0x4e, 0xb6}};
    const bool older = !strcmp(kind, "WMV2") || !strcmp(kind, "WMV1");
    must(CoCreateInstance(older ? EIGHT : CLSID_CWMV9EncMediaObject, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&mft)), "the encoder");
    IPropertyStore* props;
    must(mft->QueryInterface(IID_PPV_ARGS(&props)), "its switches");
    // Some are taken only before the types are set, some only after.
    std::vector<bool> done(argc);
    auto switches = [&](const char* when) {
        for (int i = 6; i < argc; i++) {
            const char* eq = strchr(argv[i], '=');
            const Name* found = nullptr;
            for (const Name& n : NAMES)
                if (eq && std::string((const char*)argv[i], eq) == n.name) found = &n;
            if (!found) {
                fprintf(stderr, "no switch %s\n", argv[i]);
                exit(2);
            }
            if (done[i]) continue;
            // Either kind of number: the headers don't say which it wants.
            HRESULT r = E_FAIL;
            for (VARTYPE type : {VT_I4, VT_BOOL}) {
                PROPVARIANT v;
                PropVariantInit(&v);
                v.vt = type;
                if (type == VT_BOOL)
                    v.boolVal = atoi(eq + 1) ? VARIANT_TRUE : VARIANT_FALSE;
                else
                    v.lVal = atoi(eq + 1);
                r = props->SetValue(found->key, v);
                if (SUCCEEDED(r)) break;
            }
            done[i] = SUCCEEDED(r);
            PROPVARIANT now;
            PropVariantInit(&now);
            const HRESULT got = props->GetValue(found->key, &now);
            fprintf(stderr, "%s %s: set %08lx, now %ld (%08lx)\n", when, argv[i], (unsigned long)r,
                    now.vt == VT_BOOL ? (long)(now.boolVal != 0) : now.lVal, (unsigned long)got);
        }
    };
    switches("before");

    IMFMediaType *in, *out;
    must(MFCreateMediaType(&in), "a type");
    in->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
    in->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_IYUV);
    in->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
    in->SetUINT32(MF_MT_FIXED_SIZE_SAMPLES, TRUE);
    in->SetUINT32(MF_MT_ALL_SAMPLES_INDEPENDENT, TRUE);
    in->SetUINT32(MF_MT_SAMPLE_SIZE, w * h * 3 / 2);
    in->SetUINT32(MF_MT_DEFAULT_STRIDE, w);
    MFSetAttributeSize(in, MF_MT_FRAME_SIZE, w, h);
    MFSetAttributeRatio(in, MF_MT_FRAME_RATE, 30, 1);
    MFSetAttributeRatio(in, MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
    must(mft->SetInputType(0, in, 0), "the input's type");
    bool set = false;
    for (DWORD i = 0; !set && SUCCEEDED(mft->GetOutputAvailableType(0, i, &out)); i++) {
        GUID sub;
        out->GetGUID(MF_MT_SUBTYPE, &sub);
        if (list) fprintf(stderr, "makes %.4s\n", (const char*)&sub.Data1);
        if (memcmp(&sub.Data1, kind, 4)) continue;
        out->SetUINT32(MF_MT_AVG_BITRATE, rate);
        set = true;
    }
    if (!set) must(E_FAIL, "not made here");

    IWMCodecPrivateData* own;
    must(mft->QueryInterface(IID_PPV_ARGS(&own)), "its description");
    AM_MEDIA_TYPE am;
    must(MFInitAMMediaTypeFromMFMediaType(out, FORMAT_VideoInfo, &am), "an older type");
    must(own->SetPartialOutputType((DMO_MEDIA_TYPE*)&am), "the older type");
    ULONG many = 0;
    must(own->GetPrivateData(nullptr, &many), "the description's size");
    std::vector<BYTE> extra(many);
    must(own->GetPrivateData(extra.data(), &many), "the description");
    // (Windows Media 7 has none)
    if (many < 4 && strcmp(kind, "WMV1")) must(E_FAIL, "a short description");
    const ULONG own_bytes = many;
    extra.resize(4);
    if (own_bytes) out->SetBlob(MF_MT_USER_DATA, extra.data(), own_bytes);
    must(mft->SetOutputType(0, out, 0), "the output's type");
    switches("after");
    fprintf(stderr, "description %02x %02x %02x %02x\n", extra[0], extra[1], extra[2], extra[3]);

    FILE* from = fopen(argv[1], "rb");
    FILE* to = fopen(argv[5], "wb");
    if (!from || !to) must(E_FAIL, "a file");
    auto word = [&](UINT32 v) { fwrite(&v, 4, 1, to); };
    word(0xC5000000);
    word(4);
    fwrite(extra.data(), 1, 4, to);
    word(h);
    word(w);
    word(12);
    word(0);
    word(0);
    word(30);

    mft->ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
    mft->ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
    MFT_OUTPUT_STREAM_INFO info;
    must(mft->GetOutputStreamInfo(0, &info), "the output's size");
    UINT32 pictures = 0, empty = 0;
    auto drain = [&] {
        for (;;) {
            IMFSample* s;
            IMFMediaBuffer* b;
            must(MFCreateSample(&s), "a sample");
            must(MFCreateMemoryBuffer(info.cbSize > 1 << 20 ? info.cbSize : 1 << 20, &b), "a buffer");
            s->AddBuffer(b);
            MFT_OUTPUT_DATA_BUFFER o = {0, s, 0, nullptr};
            DWORD status;
            const HRESULT r = mft->ProcessOutput(0, 1, &o, &status);
            if (r == MF_E_TRANSFORM_NEED_MORE_INPUT) {
                b->Release();
                s->Release();
                return;
            }
            must(r, "a picture out");
            BYTE* p;
            DWORD n;
            must(b->Lock(&p, nullptr, &n), "its bytes");
            LONGLONG time = 0;
            UINT32 key = 0;
            s->GetSampleTime(&time);
            s->GetUINT32(MFSampleExtension_CleanPoint, &key);
            if (n) {
                word(n | (key ? 0x80000000u : 0));
                word((UINT32)(time / 10000));
                fwrite(p, 1, n, to);
                pictures++;
            } else {
                empty++;
            }
            b->Unlock();
            b->Release();
            s->Release();
        }
    };
    const DWORD size = w * h * 3 / 2;
    std::vector<BYTE> picture(size);
    for (LONGLONG k = 0; fread(picture.data(), 1, size, from) == size; k++) {
        IMFSample* s;
        IMFMediaBuffer* b;
        BYTE* p;
        must(MFCreateSample(&s), "a sample");
        must(MFCreateMemoryBuffer(size, &b), "a buffer");
        must(b->Lock(&p, nullptr, nullptr), "its bytes");
        memcpy(p, picture.data(), size);
        b->Unlock();
        b->SetCurrentLength(size);
        s->AddBuffer(b);
        s->SetSampleTime(k * 10000000 / 30);
        s->SetSampleDuration(10000000 / 30);
        HRESULT r = mft->ProcessInput(0, s, 0);
        if (r == MF_E_NOTACCEPTING) {
            drain();
            r = mft->ProcessInput(0, s, 0);
        }
        must(r, "a picture in");
        s->Release();
        b->Release();
        drain();
    }
    mft->ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
    mft->ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0);
    drain();
    fseek(to, 0, SEEK_SET);
    word(0xC5000000 | pictures);
    fclose(to);
    fprintf(stderr, "%u pictures, %u left out\n", pictures, empty);
    return 0;
}
