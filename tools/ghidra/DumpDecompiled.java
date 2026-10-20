// Dumps every function as decompiled C (with address headers) plus a function index.
// args[0] = output directory
import ghidra.app.script.GhidraScript;
import ghidra.app.decompiler.*;
import ghidra.app.util.exporter.CppExporter;
import ghidra.program.model.listing.*;
import ghidra.program.model.symbol.*;
import ghidra.program.model.address.*;
import java.io.*;
import java.util.*;

public class DumpDecompiled extends GhidraScript {
    @Override
    public void run() throws Exception {
        String[] args = getScriptArgs();
        File outDir = new File(args[0]);
        outDir.mkdirs();
        String base = currentProgram.getName().replace(".dll", "").replace(".exe", "");

        DecompInterface ifc = new DecompInterface();
        DecompileOptions opts = new DecompileOptions();
        ifc.setOptions(opts);
        ifc.toggleCCode(true);
        ifc.toggleSyntaxTree(true);
        ifc.setSimplificationStyle("decompile");
        ifc.openProgram(currentProgram);

        FunctionManager fm = currentProgram.getFunctionManager();
        List<Function> funcs = new ArrayList<>();
        for (Function f : fm.getFunctions(true)) funcs.add(f);
        funcs.sort(Comparator.comparing(f -> f.getEntryPoint()));

        try (PrintWriter idx = new PrintWriter(new FileWriter(new File(outDir, base + "_functions.tsv")));
             PrintWriter c = new PrintWriter(new FileWriter(new File(outDir, base + "_decompiled.c")))) {
            idx.println("address\tsize\tname\tsignature\tcallers\tis_thunk\tis_external");
            int n = 0, failed = 0;
            for (Function f : funcs) {
                if (monitor.isCancelled()) break;
                n++;
                if (n % 200 == 0) println("decompiled " + n + "/" + funcs.size());
                long size = f.getBody().getNumAddresses();
                int callers = f.getCallingFunctions(monitor).size();
                idx.println(f.getEntryPoint() + "\t" + size + "\t" + f.getName(true) + "\t" +
                            f.getPrototypeString(true, false) + "\t" + callers + "\t" +
                            f.isThunk() + "\t" + f.isExternal());
                if (f.isExternal() || f.isThunk()) continue;
                c.println("\n// ======================================================================");
                c.println("// " + f.getName(true) + " @ " + f.getEntryPoint() + "  size=" + size + "  callers=" + callers);
                c.println("// ======================================================================");
                DecompileResults res = ifc.decompileFunction(f, 120, monitor);
                if (res != null && res.decompileCompleted() && res.getDecompiledFunction() != null) {
                    c.println(res.getDecompiledFunction().getC());
                } else {
                    failed++;
                    c.println("// DECOMPILE FAILED: " + (res == null ? "null" : res.getErrorMessage()));
                }
            }
            println("Dumped " + n + " functions, " + failed + " failed");
        }

        // Exports
        try (PrintWriter w = new PrintWriter(new FileWriter(new File(outDir, base + "_symbols.tsv")))) {
            w.println("address\tname\ttype\tnamespace");
            SymbolTable st = currentProgram.getSymbolTable();
            for (Symbol s : st.getAllSymbols(false)) {
                if (s.getSymbolType() == SymbolType.FUNCTION || s.getSymbolType() == SymbolType.LABEL || s.getSymbolType() == SymbolType.CLASS) {
                    if (s.getName().startsWith("LAB_") || s.getName().startsWith("DAT_") || s.getName().startsWith("switchD")) continue;
                    w.println(s.getAddress() + "\t" + s.getName(true) + "\t" + s.getSymbolType() + "\t" + s.getParentNamespace().getName(true));
                }
            }
        }

        // Whole-program C/H export (data types, globals)
        try {
            CppExporter exp = new CppExporter();
            exp.export(new File(outDir, base + "_export.c"), currentProgram, null, monitor);
            println("CppExporter done");
        } catch (Throwable t) {
            println("CppExporter failed: " + t);
        }
        ifc.dispose();
    }
}
