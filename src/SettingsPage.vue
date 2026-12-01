<script setup lang="ts">
import type { CloseAction, Theme } from './settings';

const theme = defineModel<Theme>('theme', { required: true });
const closeAction = defineModel<CloseAction>('closeAction', { required: true });

const props = defineProps<{
  hosts: number;
  runs: number;
}>();

const THEMES: { value: Theme; label: string; hint: string }[] = [
  { value: 'system', label: '跟随系统', hint: '随 Windows 的深浅色设置自动切换' },
  { value: 'light', label: '浅色', hint: '始终使用浅色界面' },
  { value: 'dark', label: '深色', hint: '始终使用深色界面' },
];

const CLOSE_ACTIONS: { value: CloseAction; label: string; hint: string }[] = [
  { value: 'tray', label: '收进系统托盘', hint: '继续在后台探测，点托盘图标可重新打开窗口' },
  { value: 'quit', label: '直接退出', hint: '关闭窗口时停止探测并退出程序' },
];
</script>

<template>
  <div class="page settings-page">
    <header class="page-head">
      <div>
        <h1>设置</h1>
        <p>这里的选择随配置保存，下次启动沿用；探测参数仍在监测页顶部调整。</p>
      </div>
    </header>

    <div class="settings-grid">
      <section class="panel settings-card">
        <h2>外观</h2>
        <div class="choices">
          <label v-for="item in THEMES" :key="item.value" class="choice">
            <input v-model="theme" type="radio" :value="item.value">
            <span><strong>{{ item.label }}</strong><small>{{ item.hint }}</small></span>
          </label>
        </div>
      </section>

      <section class="panel settings-card">
        <h2>关闭窗口</h2>
        <div class="choices">
          <label v-for="item in CLOSE_ACTIONS" :key="item.value" class="choice">
            <input v-model="closeAction" type="radio" :value="item.value">
            <span><strong>{{ item.label }}</strong><small>{{ item.hint }}</small></span>
          </label>
        </div>
      </section>

      <section class="panel settings-card">
        <h2>数据</h2>
        <dl class="settings-list">
          <div><dt>监测目标</dt><dd>{{ props.hosts }} 个</dd></div>
          <div><dt>保存的结果</dt><dd>{{ props.runs }} 组</dd></div>
          <div><dt>存储位置</dt><dd>程序目录 data/pingledger.db</dd></div>
        </dl>
        <p class="hint">普通历史保留最近 7 天并每小时清理；结束的结果会一直保留，直到在「保存结果列表」里手动删除。删除目标会连同它在各结果里的样本一起删除。</p>
      </section>

      <section class="panel settings-card">
        <h2>关于</h2>
        <p class="settings-about"><strong>PingLedger 0.1.1</strong>
          <span class="hint">便携版 Windows ICMP 监测工具：不限目标数量，按结果组保存样本，可导出 XLSX。单文件运行，无需安装。</span>
        </p>
        <p class="hint">同一数据目录只允许运行一个实例；重复启动会激活已有窗口。许可：MIT。</p>
      </section>
    </div>
  </div>
</template>
