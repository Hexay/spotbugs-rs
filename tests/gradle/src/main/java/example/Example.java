package example;

import java.io.FileInputStream;
import java.io.IOException;
import java.util.Date;

public class Example {
    private final Date date;
    private int unread;

    public Example(Date date) {
        this.date = date;
        unread = 1;
    }

    public Date getDate() {
        return date;
    }

    public int first(String name) throws IOException {
        FileInputStream stream = new FileInputStream(name);
        return stream.read();
    }

    public boolean isExample(String name) {
        return name == "example";
    }
}
