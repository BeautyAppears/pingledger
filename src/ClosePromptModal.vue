<script setup lang="ts">
import { ref, watch } from 'vue';
import { NButton, NCheckbox, NModal } from 'naive-ui';
import AppIcon from './AppIcon.vue';
import type { CloseAction } from './settings';

const show = defineModel<boolean>('show', { required: true });

const emit = defineEmits<{
  choose: [action: CloseAction, remember: boolean];
}>();

const remember = ref(true);

watch(show, (visible) => {
  if (visible) remember.value = true;
});

function pick(action: CloseAction): void {
  show.value = false;
  emit('choose', action, remember.value);
}
</script>

<template>
  <NModal
    v-model:show="show"
    preset="card"
    size="small"
    title="关闭窗口"
    :bordered="false"
    :segmented="{ footer: 'soft' }"
    :style="{ width: 'min(420px, 92vw)' }"
    :mask-closable="true"
    :close-on-esc="true"
  >
    <div class="close-modal-body">
      <p class="close-modal-desc">
        点击关闭按钮时，希望将 PingLedger 收进系统托盘继续在后台监测，还是直接退出程序？
      </p>
      <p class="field-meta">之后可随时在「设置 → 关闭窗口」中修改。</p>
      <NCheckbox v-model:checked="remember" size="small" class="close-remember">
        记住我的选择，以后不再询问
      </NCheckbox>
    </div>

    <template #footer>
      <div class="close-modal-footer">
        <NButton size="small" quaternary @click="show = false">取消</NButton>
        <div class="close-modal-actions">
          <NButton size="small" type="error" secondary @click="pick('quit')">
            <template #icon><AppIcon name="power" :size="14" /></template>
            直接退出
          </NButton>
          <NButton size="small" type="primary" @click="pick('tray')">
            <template #icon><AppIcon name="monitor" :size="14" /></template>
            收进托盘
          </NButton>
        </div>
      </div>
    </template>
  </NModal>
</template>
