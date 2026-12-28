package me.aurora.companion.forge;

import java.util.ArrayList;
import java.util.List;

/**
 * 小七把「动作执行结果」送回启动器的暂存队列。
 *
 * <p>服务端 AI 线程只负责 push，客户端 tick 定期 drain 并 POST 给启动器的 /result，
 * 启动器把它写成对话里的一条系统消息——这样伙伴下一轮就知道自己到底做成没有，
 * 而不是永远以为「我这就去」。队列上限防刷屏，超了丢最旧的。</p>
 */
public final class CompanionResults {
    private static final int MAX_PENDING = 8;
    private static final List<String> PENDING = new ArrayList<>();
    private static volatile String latestState = "";

    private CompanionResults() {
    }

    static synchronized void push(String message) {
        if (message == null || message.isBlank()) {
            return;
        }
        if (PENDING.size() >= MAX_PENDING) {
            PENDING.remove(0);
        }
        PENDING.add(message.length() > 160 ? message.substring(0, 160) : message);
    }

    /** 取走并清空；没有新结果时返回空列表。 */
    static synchronized List<String> drain() {
        if (PENDING.isEmpty()) {
            return List.of();
        }
        List<String> copy = new ArrayList<>(PENDING);
        PENDING.clear();
        return copy;
    }

    static synchronized void clear() {
        PENDING.clear();
        latestState = "";
    }

    /** 服务端 AI 线程定期刷新的小七现状（模式 + 随身栏）；客户端只读字符串。 */
    static void publishState(String state) {
        latestState = state == null ? "" : state;
    }

    public static String state() {
        return latestState;
    }
}
