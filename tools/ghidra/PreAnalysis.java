import ghidra.app.script.GhidraScript;
public class PreAnalysis extends GhidraScript {
    @Override
    public void run() throws Exception {
        setAnalysisOption(currentProgram, "Decompiler Parameter ID", "true");
        setAnalysisOption(currentProgram, "Aggressive Instruction Finder", "true");
        println("PreAnalysis: options set");
    }
}
