import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.Collections;
import java.util.GregorianCalendar;
import java.util.HashMap;
import java.util.Map;

/** Built by tools/build-hidden-supertypes.sh, which leaves out `Absent` and `AbsentClass`. */
interface Absent {
}

class AbsentClass {
}

class Embraced {
    ThreadLocal<String> before = new ThreadLocal<>();
    ThreadLocal<Inner> after = new ThreadLocal<>();

    class Inner implements Absent {
        int value;

        int value() {
            return value;
        }
    }
}

class EmbracedDeeply {
    class Middle {
        ThreadLocal<String> before = new ThreadLocal<>();

        class Inner extends AbsentClass {
            int two() {
                return 2;
            }
        }
    }
}

class HiddenStream extends FileInputStream implements Absent {
    HiddenStream(String name) throws IOException {
        super(name);
    }
}

class StreamUser {
    int hidden() throws IOException {
        HiddenStream stream = new HiddenStream("a");
        return stream.read();
    }

    int known() throws IOException {
        InputStream stream = new FileInputStream("a");
        return stream.read();
    }
}

class HiddenCalendar extends GregorianCalendar implements Absent {
}

class CalendarUser {
    static final HiddenCalendar HIDDEN = new HiddenCalendar();
    static final GregorianCalendar KNOWN = new GregorianCalendar();

    void change() {
        HIDDEN.add(1, 1);
        KNOWN.add(1, 1);
    }
}

class HiddenMap extends HashMap<String, String> implements Absent {
}

class BackedByHidden {
    private HiddenMap map = new HiddenMap();
    private final Map<String, String> view = Collections.synchronizedMap(map);

    public HiddenMap getMap() {
        return map;
    }

    public void put(String key) {
        synchronized (view) {
            view.put(key, key);
        }
    }
}

class BackedByKnown {
    private HashMap<String, String> map = new HashMap<>();
    private final Map<String, String> view = Collections.synchronizedMap(map);

    public HashMap<String, String> getMap() {
        return map;
    }

    public void put(String key) {
        synchronized (view) {
            view.put(key, key);
        }
    }
}

class Leaking extends AbsentClass {
    int first;

    Leaking() throws IOException {
        InputStream stream = new FileInputStream("a");
        first = stream.read();
    }
}

class LeakingInterface implements Absent {
    int first;

    LeakingInterface(String name) throws IOException {
        InputStream stream = new FileInputStream(name);
        if (first == 0) {
            first = stream.read();
        }
    }
}

interface Named {
    String name();
}

abstract class NamedBase implements Named {
    int length;

    NamedBase(int added) {
        length = name().length() + added;
    }
}

class NamedFirst extends NamedBase {
    private final String name;

    NamedFirst(String name) {
        super(1);
        this.name = name;
    }

    public String name() {
        return name;
    }
}

class NamedSecond extends NamedBase {
    private final String name;

    NamedSecond(String name) {
        super(2);
        this.name = name;
    }

    public String name() {
        return name;
    }
}

class Zebra extends NamedBase {
    private final String name;

    Zebra(String name) {
        super(3);
        this.name = name;
    }

    public String name() {
        return name;
    }
}

class NamedHidden extends AbsentClass implements Named {
    public String name() {
        return "hidden";
    }
}
