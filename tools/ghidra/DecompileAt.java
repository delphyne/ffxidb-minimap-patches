// Decompile the functions containing the given addresses, plus every
// function they call (one level). args[0] = output file, args[1..] = hex
// addresses. For a project that is already analysed (run with -process
// -noanalysis), so one more look costs seconds instead of minutes.
import ghidra.app.script.GhidraScript;
import ghidra.app.decompiler.*;
import ghidra.program.model.listing.*;
import ghidra.program.model.address.*;
import java.io.*;
import java.util.*;

public class DecompileAt extends GhidraScript {
    @Override
    public void run() throws Exception {
        String[] args = getScriptArgs();
        Listing listing = currentProgram.getListing();
        LinkedHashMap<Function, String> why = new LinkedHashMap<>();
        for (int i = 1; i < args.length; i++) {
            Address a = toAddr(Long.parseLong(args[i].replace("0x", ""), 16));
            Function f = listing.getFunctionContaining(a);
            if (f == null) {
                f = createFunction(a, null);
            }
            if (f == null) {
                println("no function at " + a);
                continue;
            }
            why.put(f, "requested " + a);
        }
        for (Function f : new ArrayList<>(why.keySet())) {
            for (Function c : f.getCalledFunctions(monitor)) why.putIfAbsent(c, "called by " + f.getName());
        }
        DecompInterface ifc = new DecompInterface();
        ifc.setOptions(new DecompileOptions());
        ifc.openProgram(currentProgram);
        try (PrintWriter w = new PrintWriter(new File(args[0]))) {
            for (Map.Entry<Function, String> e : why.entrySet()) {
                Function f = e.getKey();
                w.println("// ===== " + f.getName() + " @ " + f.getEntryPoint() + " (" + e.getValue() + ")");
                DecompileResults res = ifc.decompileFunction(f, 120, monitor);
                if (res != null && res.getDecompiledFunction() != null) {
                    w.println(res.getDecompiledFunction().getC());
                } else {
                    w.println("// decompile failed");
                }
                w.println();
            }
        }
        ifc.dispose();
        println("DecompileAt: wrote " + why.size() + " functions");
    }
}
