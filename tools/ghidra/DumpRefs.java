// Targeted decompile for a large raw image: args[0] = output dir, args[1..] = hex
// addresses of interest (globals, string constants, code sites). Every function
// that references one of them is decompiled, plus the functions it calls and the
// functions that call it (one level each). Also writes a whole-program
// functions.tsv so later rounds can pick more targets without re-analysing.
import ghidra.app.script.GhidraScript;
import ghidra.app.decompiler.*;
import ghidra.program.model.listing.*;
import ghidra.program.model.symbol.*;
import ghidra.program.model.address.*;
import java.io.*;
import java.util.*;

public class DumpRefs extends GhidraScript {
    @Override
    public void run() throws Exception {
        String[] args = getScriptArgs();
        File outDir = new File(args[0]);
        outDir.mkdirs();
        Listing listing = currentProgram.getListing();
        ReferenceManager rm = currentProgram.getReferenceManager();

        try (PrintWriter fw = new PrintWriter(new File(outDir, "functions.tsv"))) {
            fw.println("address\tsize\tname\tcallers");
            for (Function f : listing.getFunctions(true)) {
                fw.println(f.getEntryPoint() + "\t" + f.getBody().getNumAddresses() + "\t"
                    + f.getName() + "\t" + f.getCallingFunctions(monitor).size());
            }
        }

        LinkedHashMap<Function, String> why = new LinkedHashMap<>();
        for (int i = 1; i < args.length; i++) {
            Address a = toAddr(Long.parseLong(args[i].replace("0x", ""), 16));
            int n = 0;
            for (Reference r : rm.getReferencesTo(a)) {
                Function f = listing.getFunctionContaining(r.getFromAddress());
                if (f == null) continue;
                why.merge(f, "refs " + a + " from " + r.getFromAddress(), (x, y) -> x + "; " + y);
                n++;
            }
            println("target " + a + ": " + n + " references");
        }
        List<Function> seeds = new ArrayList<>(why.keySet());
        for (Function f : seeds) {
            for (Function c : f.getCalledFunctions(monitor)) why.putIfAbsent(c, "called by " + f.getName());
            for (Function c : f.getCallingFunctions(monitor)) why.putIfAbsent(c, "calls " + f.getName());
        }

        DecompInterface ifc = new DecompInterface();
        ifc.setOptions(new DecompileOptions());
        ifc.openProgram(currentProgram);
        try (PrintWriter w = new PrintWriter(new File(outDir, "refs_decompiled.c"))) {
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
        println("DumpRefs: wrote " + why.size() + " functions");
    }
}
