# P32 主题 8：Unwind 边界

区分四类：Result::Err（七阶段确定性故障）、panic/unwind（catch_unwind 证明交换前零变更，uw02）、
process abort（UNVERIFIED）、durable crash（BLOCKED）。源码审计：受保护模块零 impl Drop、零内部
可变性、零 unsafe，默认 unwind 策略。仅声明 PRE_PUBLICATION_UNWIND_MODEL_VERIFIED。
