// args[0] = TSV of "address<TAB>name[<TAB>comment]" ; renames functions (creating namespaces from A::B) and adds plate comments
import ghidra.app.script.GhidraScript;
import ghidra.program.model.listing.*;
import ghidra.program.model.symbol.*;
import ghidra.program.model.address.*;
import java.io.*;
import java.util.*;

public class ApplyNames extends GhidraScript {
    @Override
    public void run() throws Exception {
        String[] args = getScriptArgs();
        BufferedReader r = new BufferedReader(new FileReader(args[0]));
        String line; int n = 0;
        SymbolTable st = currentProgram.getSymbolTable();
        while ((line = r.readLine()) != null) {
            if (line.isBlank() || line.startsWith("#")) continue;
            String[] p = line.split("\t");
            Address a = toAddr(Long.parseLong(p[0], 16));
            Function f = getFunctionAt(a);
            if (f == null) { println("no function at " + p[0]); continue; }
            String full = p[1];
            Namespace ns = currentProgram.getGlobalNamespace();
            String name = full;
            int i = full.lastIndexOf("::");
            if (i > 0) {
                String nsName = full.substring(0, i);
                name = full.substring(i + 2);
                ns = st.getNamespace(nsName, currentProgram.getGlobalNamespace());
                if (ns == null) ns = st.createClass(currentProgram.getGlobalNamespace(), nsName, SourceType.USER_DEFINED);
            }
            f.setName(name, SourceType.USER_DEFINED);
            if (ns != null) f.setParentNamespace(ns);
            if (p.length > 2 && !p[2].isBlank()) setPlateComment(a, p[2]);
            n++;
        }
        println("ApplyNames: renamed " + n);
    }
}
