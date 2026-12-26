import edu.umd.cs.findbugs.FindBugs2;

/**
 * Counts the identity hash codes that a run of SpotBugs hands out. Run it with
 * -XX:+UnlockExperimentalVMOptions -XX:hashCode=3, which numbers objects in the order in which they
 * are first asked. The arguments are those of FindBugs2.
 */
public class CountHashes {
    public static void main(String[] args) throws Exception {
        int before = System.identityHashCode(new Object());
        FindBugs2.main(args);
        System.err.println("identity hash codes: " + before + " before, "
                + (System.identityHashCode(new Object()) - before) + " during the analysis");
    }
}
