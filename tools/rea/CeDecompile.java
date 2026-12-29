// Decompiles a Windows CE ROM module with its system calls named and typed
// (R740; tools/rea/README.md "Named"). Script arguments: the file
// ce_imports.py wrote, then the output .c file.
//
// Dell's code is read for hardware facts only (docs/CLEANROOM.md): the
// output goes under local/, never into the repository.
import ghidra.app.decompiler.*;
import ghidra.app.script.GhidraScript;
import ghidra.app.util.parser.FunctionSignatureParser;
import ghidra.app.cmd.function.ApplyFunctionSignatureCmd;
import ghidra.program.model.address.*;
import ghidra.program.model.data.*;
import ghidra.program.model.listing.*;
import ghidra.program.model.mem.*;
import ghidra.program.model.symbol.*;
import ghidra.framework.Application;
import java.io.*;
import java.nio.file.*;
import java.util.*;

public class CeDecompile extends GhidraScript {
    /** Windows CE's own calls, which no Windows archive has. */
    static final String[] CE = {
        "int KernelIoControl(uint code, void * in, uint inLen, void * out, uint outLen, uint * got)",
        "int VirtualCopy(void * to, void * from, uint size, uint protect)",
        "int InterruptInitialize(uint sysintr, void * event, void * data, uint size)",
        "void InterruptDone(uint sysintr)",
        "void InterruptDisable(uint sysintr)",
        "int SetInterruptEvent(uint sysintr)",
        "int EventModify(void * event, uint what)",
        "int CeSetThreadPriority(void * thread, int priority)",
        "int CeGetThreadPriority(void * thread)",
        "uint SetProcPermissions(uint p)",
        "uint GetCurrentPermissions(void)",
        "int SetKMode(int on)",
        "void * MapPtrToProcess(void * p, void * process)",
        "void * MapCallerPtr(void * p, uint size)",
        "void * MmMapIoSpace(uint physLow, uint physHigh, uint size, int cache)",
        "void * MmMapIoSpace(uint physLow, uint physHigh, uint size, int cache)",
        "void MmUnmapIoSpace(void * p, uint size)",
        "void CeSetPowerOnEvent(void * event)",
        "uint GetSystemPowerState(void * name, uint len, uint * flags)",
        "uint SetSystemPowerState(ushort * name, uint flags, uint options)",
        "uint PowerPolicyNotify(uint message, uint data)",
        "void * SetPowerRequirement(ushort * device, int dx, uint flags, void * state, uint stateFlags)",
        "uint DevicePowerNotify(ushort * device, int dx, uint flags)",
        "int CeLogSetZones(uint a, uint b, uint c)",
        "uint GetIdleTime(void)",
        "int CeRunAppAtEvent(ushort * app, int event)",
        "void PowerOffSystem(void)",
        "int LockPages(void * p, uint size, uint * pfns, int opts)",
        "int UnlockPages(void * p, uint size)",
        "void * AllocPhysMem(uint size, uint protect, uint align, uint flags, uint * phys)",
        "int InterlockedTestExchange(int * at, int old, int new)",
        "int InterlockedCompareExchange(int * at, int new, int old)",
        "int InterlockedExchange(int * at, int new)",
        "int InterlockedIncrement(int * at)",
        "int InterlockedDecrement(int * at)",
        "void CacheSync(uint flags)",
        "void CacheRangeFlush(void * p, uint size, uint flags)",
        "uint __rt_udiv(uint by, uint n)",
        "int __rt_sdiv(int by, int n)",
        "ulonglong __rt_udiv64by64(ulonglong n, ulonglong by)",
        "int keybd_event_ce(uint vk, uint scan, uint flags, uint extra)",
        "int PostKeybdMessage(void * w, uint vk, uint state, uint n, uint * s, uint * c)",
        "void * CreateMsgQueue(ushort * name, void * opts)",
        "int WriteMsgQueue(void * q, void * p, uint n, uint wait, uint flags)",
        "int ReadMsgQueue(void * q, void * p, uint n, uint * got, uint wait, uint * flags)",
        "void * RequestPowerNotifications(void * q, uint flags)",
        "void * ActivateDeviceEx(ushort * key, void * init, uint n, void * params)",
    };

    final Map<String, FunctionDefinition> types = new HashMap<>();

    @Override
    public void run() throws Exception {
        String[] a = getScriptArgs();
        Memory mem = currentProgram.getMemory();
        AddressSpace sp = currentProgram.getAddressFactory().getDefaultAddressSpace();
        SymbolTable st = currentProgram.getSymbolTable();
        long base = currentProgram.getImageBase().getOffset();
        loadTypes();
        Map<Long, String> slots = new LinkedHashMap<>();
        for (String line : Files.readAllLines(Paths.get(a[0]))) {
            String[] f = line.split("\t");
            if (f.length < 4) continue;
            long at = Long.parseLong(f[1], 16);
            if (f[0].equals("S")) {
                int size = (int) Long.parseLong(f[3], 16);
                byte[] b = new byte[size];
                try { mem.getBytes(sp.getAddress(base + Long.parseLong(f[2], 16)), b); } catch (MemoryAccessException e) { }
                MemoryBlock blk = mem.createInitializedBlock("placed_" + f[2], sp.getAddress(at),
                    new ByteArrayInputStream(b), size, monitor, false);
                blk.setWrite(true);
            } else slots.put(at, f[3]);
        }
        DataTypeManager dtm = currentProgram.getDataTypeManager();
        for (Map.Entry<Long, String> e : slots.entrySet()) {
            Address at = sp.getAddress(e.getKey());
            try {
                clearListing(at, at.add(3));
                FunctionDefinition d = types.get(e.getValue());
                DataType t = d == null ? PointerDataType.dataType : new PointerDataType(d, dtm);
                createData(at, t);
                createLabel(at, "imp_" + e.getValue(), true);
            } catch (Exception x) { println("slot " + e + ": " + x.getMessage()); }
        }
        // an import's stub: two or three instructions that jump through its slot
        FunctionManager fm = currentProgram.getFunctionManager();
        Set<Address> skip = new HashSet<>();
        int named = 0;
        for (Function f : fm.getFunctions(true)) {
            if (f.getBody().getNumAddresses() > 20) continue;
            Long hit = null;
            InstructionIterator it = currentProgram.getListing().getInstructions(f.getBody(), true);
            while (it.hasNext())
                for (Object o : refs(it.next()))
                    if (slots.containsKey(o)) hit = (Long) o;
            if (hit == null) continue;
            String n = slots.get(hit);
            try {
                f.setName(n + (st.getGlobalSymbols(n).isEmpty() ? "" : "_"), SourceType.USER_DEFINED);
                FunctionDefinition d = types.get(n);
                if (d != null) new ApplyFunctionSignatureCmd(f.getEntryPoint(), d, SourceType.USER_DEFINED).applyTo(currentProgram);
                skip.add(f.getEntryPoint());
                named++;
            } catch (Exception x) { println("stub " + n + ": " + x.getMessage()); }
        }
        // the shared CPLD shadow's set and clear helpers (docs/hw/cpld.md)
        FunctionSignatureParser sig = new FunctionSignatureParser(dtm, null);
        for (Function f : fm.getFunctions(true)) {
            if (skip.contains(f.getEntryPoint())) continue;
            int shadow = 0, orr = 0, bic = 0;
            InstructionIterator it = currentProgram.getListing().getInstructions(f.getBody(), true);
            while (it.hasNext()) {
                Instruction i = it.next();
                String m = i.getMnemonicString();
                if (m.startsWith("orr")) orr++;
                if (m.startsWith("bic") || m.startsWith("mvn") || m.startsWith("and")) bic++;
                for (Object o : refs(i)) { long v = (Long) o; if (v >= 0xAC001320L && v < 0xAC001348L) shadow++; }
            }
            if (shadow < 8 || orr + bic < 8) continue;
            String n = (orr > bic ? "cpld_shadow_set" : "cpld_shadow_clear");
            FunctionDefinition d = sig.parse(null, "void " + n + "(int slot, uint mask)");
            f.setName(n + "_" + f.getEntryPoint(), SourceType.USER_DEFINED);
            new ApplyFunctionSignatureCmd(f.getEntryPoint(), d, SourceType.USER_DEFINED, false, false).applyTo(currentProgram);
            f.setName(n + "_" + f.getEntryPoint(), SourceType.USER_DEFINED);
            skip.add(f.getEntryPoint());
        }
        DecompInterface dec = new DecompInterface();
        dec.setOptions(new DecompileOptions());
        dec.openProgram(currentProgram);
        int done = 0;
        try (PrintWriter w = new PrintWriter(a[1], "UTF-8")) {
            for (Function f : fm.getFunctions(true)) {
                if (skip.contains(f.getEntryPoint())) continue;
                DecompileResults r = dec.decompileFunction(f, 60, monitor);
                w.println("\n//==== " + f.getEntryPoint() + " " + f.getName() + " <- " + callers(f));
                w.println(r.getDecompiledFunction() == null ? "// failed: " + r.getErrorMessage()
                    : r.getDecompiledFunction().getC().replaceAll("(?m)^\\s*(/\\* WARNING.*\\*/)?\\s*\\R", ""));
                done++;
            }
        }
        println("CeDecompile: " + done + " functions, " + named + " stubs named, " + slots.size() + " imports");
    }

    List<Long> refs(Instruction i) {
        List<Long> out = new ArrayList<>();
        for (Reference r : i.getReferencesFrom()) {
            out.add(r.getToAddress().getOffset());
            Data d = currentProgram.getListing().getDataContaining(r.getToAddress());
            try { out.add(currentProgram.getMemory().getInt(r.getToAddress()) & 0xffffffffL); } catch (MemoryAccessException e) { }
        }
        return out;
    }

    String callers(Function f) {
        StringBuilder s = new StringBuilder();
        for (Function c : f.getCallingFunctions(monitor)) s.append(c.getName()).append(' ');
        return s.toString();
    }

    void loadTypes() throws Exception {
        File g = Application.findDataFileInAnyModule("typeinfo/win32/windows_vs12_32.gdt").getFile(false);
        FileDataTypeManager w = FileDataTypeManager.openFileArchive(g, false);
        Iterator<DataType> it = w.getAllDataTypes();
        while (it.hasNext()) if (it.next() instanceof FunctionDefinition d) types.putIfAbsent(d.getName(), d);
        FunctionSignatureParser p = new FunctionSignatureParser(currentProgram.getDataTypeManager(), null);
        for (String s : CE) {
            try { FunctionDefinition d = p.parse(null, s); types.put(d.getName(), d); }
            catch (Exception x) { println("signature " + s + ": " + x.getMessage()); }
        }
    }
}
