<script setup lang="ts">
import { computed } from 'vue';
import { NRadio, NRadioGroup } from 'naive-ui';
import AppIcon, { type IconName } from './AppIcon.vue';
import type { CloseAction, Theme } from './settings';

const theme = defineModel<Theme>('theme', { required: true });
const closeAction = defineModel<CloseAction>('closeAction', { required: true });
const closeActionConfirmed = defineModel<boolean>('closeActionConfirmed', { required: true });

const props = defineProps<{
  hosts: number;
  runs: number;
}>();

type CloseMode = 'ask' | CloseAction;

const closeMode = computed<CloseMode>({
  get: () => (closeActionConfirmed.value ? closeAction.value : 'ask'),
  set: (value) => {
    if (value === 'ask') {
      closeActionConfirmed.value = false;
    } else {
      closeAction.value = value;
      closeActionConfirmed.value = true;
    }
  },
});

const THEMES: { value: Theme; label: string; hint: string; icon: IconName }[] = [
  { value: 'system', label: '跟随系统', hint: '随 Windows 的深浅色设置自动切换', icon: 'monitor' },
  { value: 'light', label: '浅色', hint: '始终使用浅色界面', icon: 'sun' },
  { value: 'dark', label: '深色', hint: '始终使用深色界面', icon: 'moon' },
];

const CLOSE_MODES: { value: CloseMode; label: string; hint: string }[] = [
  { value: 'ask', label: '关闭时询问', hint: '点击关闭按钮时弹窗询问收进托盘或直接退出' },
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
        <h2 class="settings-card-title">
          <AppIcon name="sun" :size="15" />
          <span>外观</span>
        </h2>
        <NRadioGroup v-model:value="theme" name="theme-mode" class="choices-group">
          <div class="choices">
            <div
              v-for="item in THEMES"
              :key="item.value"
              class="choice"
              :class="{ active: theme === item.value }"
              @click="theme = item.value"
            >
              <NRadio :value="item.value" />
              <div class="choice-body">
                <div class="choice-head">
                  <AppIcon :name="item.icon" :size="14" class="choice-icon" />
                  <strong>{{ item.label }}</strong>
                </div>
                <small>{{ item.hint }}</small>
              </div>
            </div>
          </div>
        </NRadioGroup>
      </section>

      <section class="panel settings-card">
        <h2 class="settings-card-title">
          <AppIcon name="power" :size="15" />
          <span>关闭窗口</span>
        </h2>
        <NRadioGroup v-model:value="closeMode" name="close-action" class="choices-group">
          <div class="choices">
            <div
              v-for="item in CLOSE_MODES"
              :key="item.value"
              class="choice"
              :class="{ active: closeMode === item.value }"
              @click="closeMode = item.value"
            >
              <NRadio :value="item.value" />
              <div class="choice-body">
                <strong>{{ item.label }}</strong>
                <small>{{ item.hint }}</small>
              </div>
            </div>
          </div>
        </NRadioGroup>
      </section>

      <section class="panel settings-card">
        <h2 class="settings-card-title">
          <AppIcon name="database" :size="15" />
          <span>数据</span>
        </h2>
        <dl class="settings-list">
          <div><dt>监测目标</dt><dd>{{ props.hosts }} 个</dd></div>
          <div><dt>保存的结果</dt><dd>{{ props.runs }} 组</dd></div>
          <div><dt>存储位置</dt><dd>程序目录 data/pingledger.db</dd></div>
        </dl>
        <p class="hint">普通历史保留最近 7 天并每小时清理；结束的结果会一直保留，直到在「保存结果列表」里手动删除。删除目标会连同它在各结果里的样本一起删除。</p>
      </section>

      <section class="panel settings-card">
        <h2 class="settings-card-title">
          <AppIcon name="info" :size="15" />
          <span>关于</span>
        </h2>
        <p class="settings-about">
          <strong>PingLedger 0.1.2</strong>
          <span class="hint">便携版 Windows ICMP 监测工具：不限目标数量，按结果组保存样本，可导出 XLSX。单文件运行，无需安装。</span>
        </p>
        <p class="hint">同一数据目录只允许运行一个实例；重复启动会激活已有窗口。许可：MIT。</p>
      </section>
    </div>
  </div>
</template>
