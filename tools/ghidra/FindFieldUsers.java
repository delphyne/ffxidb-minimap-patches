// Find functions by the structure offsets they touch, without decompiling the
// whole image. args[0] = output dir; args[1..] = groups "name:0x58,0x60,0x64":
// a function qualifies for a group when its instructions use every listed
// displacement in a memory operand. Also qualifies functions that embed any
// group written as "floats:0x40400000,0x41400000" (immediates / referenced
// constants). Qualifying functions are decompiled into <name>.c.
import ghidra.app.script.GhidraScript;
import ghidra.app.decompiler.*;
import ghidra.program.model.listing.*;
import ghidra.program.model.lang.*;
import ghidra.program.model.scalar.Scalar;
import ghidra.program.model.address.*;
import java.io.*;
import java.util.*;

public class FindFieldUsers extends GhidraScript {
    @Override
    public void run() throws Exception {
        String[] args = getScriptArgs();
        File outDir = new File(args[0]);
        outDir.mkdirs();
        Listing listing = currentProgram.getListing();
        DecompInterface ifc = new DecompInterface();
        ifc.setOptions(new DecompileOptions());
        ifc.openProgram(currentProgram);
        for (int g = 1; g < args.length; g++) {
            String[] nv = args[g].split(":");
            String name = nv[0];
            boolean floats = name.startsWith("floats");
            Set<Long> want = new HashSet<>();
            for (String h : nv[1].split(",")) want.add(Long.parseLong(h.replace("0x", ""), 16));
            List<Function> hits = new ArrayList<>();
            for (Function f : listing.getFunctions(true)) {
                Set<Long> seen = new HashSet<>();
                for (Instruction ins : listing.getInstructions(f.getBody(), true)) {
                    for (int op = 0; op < ins.getNumOperands(); op++) {
                        for (Object o : ins.getOpObjects(op)) {
                            if (o instanceof Scalar) {
                                long v = ((Scalar) o).getUnsignedValue() & 0xffffffffL;
                                if (want.contains(v)) seen.add(v);
                            }
                        }
                    }
                    if (seen.size() == want.size()) break;
                }
                if (seen.size() == want.size()) hits.add(f);
            }
            println(name + ": " + hits.size() + " functions");
            try (PrintWriter w = new PrintWriter(new File(outDir, name + ".c"))) {
                for (Function f : hits) {
                    w.println("// ===== " + f.getName() + " @ " + f.getEntryPoint() + " size " + f.getBody().getNumAddresses());
                    if (hits.size() > 400) continue; // index only
                    DecompileResults res = ifc.decompileFunction(f, 90, monitor);
                    if (res != null && res.getDecompiledFunction() != null) w.println(res.getDecompiledFunction().getC());
                    else w.println("// decompile failed");
                    w.println();
                }
            }
        }
        ifc.dispose();
    }
}
