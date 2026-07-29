import os
import json
from datetime import datetime
from typing import Optional, Dict, Any
from enum import Enum


class LogLevel(Enum):
    DEBUG = 0
    INFO = 1
    WARNING = 2
    ERROR = 3
    CRITICAL = 4


class Logger:
    def __init__(self, name: str = "cinnamon", log_dir: str = "data/logs",
                 max_size_mb: float = 10.0, max_files: int = 10):
        self.name = name
        self.log_dir = log_dir
        self.max_size_bytes = int(max_size_mb * 1024 * 1024)
        self.max_files = max_files
        self.min_level = LogLevel.INFO

        os.makedirs(log_dir, exist_ok=True)

        self.main_log = os.path.join(log_dir, f"{name}.log")
        self.error_log = os.path.join(log_dir, "errors.log")
        self.json_log = os.path.join(log_dir, f"{name}_structured.jsonl")

    def set_level(self, level: LogLevel) -> None:
        self.min_level = level

    def _should_log(self, level: LogLevel) -> bool:
        return level.value >= self.min_level.value

    def _rotate_if_needed(self, log_path: str) -> None:
        if not os.path.exists(log_path):
            return
        if os.path.getsize(log_path) < self.max_size_bytes:
            return

        base = log_path
        for i in range(self.max_files - 1, 0, -1):
            old_path = f"{base}.{i}" if i > 1 else base
            new_path = f"{base}.{i + 1}"
            if os.path.exists(old_path):
                if i == self.max_files - 1:
                    os.remove(old_path)
                else:
                    try:
                        os.replace(old_path, new_path)
                    except Exception as e:
                        print(f"Rotate rename error: {e}")

        try:
            os.replace(log_path, f"{base}.1")
        except Exception as e:
            print(f"Rotate replace error: {e}")

    def _format_message(self, level: LogLevel, message: str, context: Optional[Dict[str, Any]] = None) -> str:
        timestamp = datetime.now().isoformat()
        formatted = f"[{timestamp}] [{level.name.ljust(8)}] {message}"
        if context:
            formatted += " | " + " | ".join(f"{k}={v}" for k, v in context.items())
        return formatted

    def _write_to_file(self, filepath: str, content: str) -> None:
        self._rotate_if_needed(filepath)
        try:
            with open(filepath, "a", encoding="utf-8") as f:
                f.write(content + "\n")
        except Exception as e:
            print(f"Failed to write log: {e}")

    def _write_json(self, data: Dict[str, Any]) -> None:
        try:
            self._rotate_if_needed(self.json_log)
            with open(self.json_log, "a", encoding="utf-8") as f:
                json.dump(data, f, separators=(',', ':'))
                f.write("\n")
        except Exception as e:
            print(f"Failed to write structured log: {e}")

    def log(self, level: LogLevel, message: str, **context) -> None:
        if not self._should_log(level):
            return

        formatted = self._format_message(level, message, context if context else None)
        self._write_to_file(self.main_log, formatted)

        if level.value >= LogLevel.ERROR.value:
            self._write_to_file(self.error_log, formatted)

        entry: Dict[str, Any] = {
            "timestamp": datetime.now().isoformat(),
            "level": level.name,
            "message": message,
            "logger": self.name
        }
        if context:
            entry["context"] = context
        self._write_json(entry)

        if level == LogLevel.CRITICAL:
            print(f"CRITICAL: {message}")

    def debug(self, message: str, **context) -> None:
        self.log(LogLevel.DEBUG, message, **context)

    def info(self, message: str, **context) -> None:
        self.log(LogLevel.INFO, message, **context)

    def warning(self, message: str, **context) -> None:
        self.log(LogLevel.WARNING, message, **context)

    def error(self, message: str, **context) -> None:
        self.log(LogLevel.ERROR, message, **context)

    def critical(self, message: str, **context) -> None:
        self.log(LogLevel.CRITICAL, message, **context)

    def command(self, user_id: str, username: str, command: str, **context) -> None:
        self.info(f"Command executed: {command}", user_id=user_id, username=username, **context)

    def command_error(self, user_id: str, username: str, command: str, error: str, **context) -> None:
        self.error(f"Command error: {command} - {error}", user_id=user_id, username=username, **context)


_global_logger: Optional[Logger] = None


def get_logger() -> Logger:
    global _global_logger
    if _global_logger is None:
        _global_logger = Logger()
    return _global_logger


def init_logger(name: str = "cinnamon", log_dir: str = "data/logs",
                max_size_mb: float = 10.0, max_files: int = 10) -> Logger:
    global _global_logger
    _global_logger = Logger(name, log_dir, max_size_mb, max_files)
    return _global_logger
